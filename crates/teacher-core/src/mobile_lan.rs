//! Optional Mobile Wi-Fi LAN pairing, 6-digit PIN login, lockout & session manager.
//!
//! Disabled by default on every server start. When the teacher explicitly enables
//! mobile pairing from the desktop UI, a separate LAN HTTP listener is opened with
//! an offline SVG QR code and a freshly generated 6-digit PIN. Mobile clients never
//! receive the desktop localhost API token; they must exchange the PIN for a
//! revocable, expiring session token.

use crate::firewall::mobile_firewall_status;
use crate::http_api::json_escape;
use qlpm_common::crypto::{ct_eq, hex_encode, random_bytes};
use qlpm_common::discovery::local_lan_ipv4s;
use qlpm_common::qr;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DEFAULT_MOBILE_HTTP_PORT: u16 = 8788;
pub const MOBILE_FALLBACK_PORT_END: u16 = 8795;
pub const MOBILE_DEFAULT_TTL_MINS: u64 = 120;
pub const MOBILE_MIN_TTL_MINS: u64 = 30;
pub const MOBILE_MAX_TTL_MINS: u64 = 240;
pub const MOBILE_MAX_PIN_FAILURES: u32 = 5;
pub const MOBILE_LOCKOUT_SECS: u64 = 300;
pub const MOBILE_MAX_SESSIONS: usize = 8;
const MAX_TRACKED_ATTEMPT_IPS: usize = 256;
const MAX_QR_INTERFACES: usize = 6;

#[derive(Debug, Clone)]
pub struct MobileInterface {
    pub ip: String,
    pub url: String,
    pub qr_svg: String,
}

#[derive(Debug, Clone)]
pub struct MobileStatusSnapshot {
    pub enabled: bool,
    pub port: u16,
    pub pin: String,
    pub remaining_secs: u64,
    pub expires_at_unix: u64,
    pub sessions_count: usize,
    pub firewall_state: String,
    pub firewall_message: String,
    pub interfaces: Vec<MobileInterface>,
}

impl MobileStatusSnapshot {
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            port: DEFAULT_MOBILE_HTTP_PORT,
            pin: String::new(),
            remaining_secs: 0,
            expires_at_unix: 0,
            sessions_count: 0,
            firewall_state: "ok".to_string(),
            firewall_message: String::new(),
            interfaces: Vec::new(),
        }
    }

    pub fn to_json(&self) -> String {
        let interfaces_json: Vec<String> = self
            .interfaces
            .iter()
            .map(|iface| {
                format!(
                    r#"{{"ip":"{}","url":"{}","qr_svg":"{}"}}"#,
                    json_escape(&iface.ip),
                    json_escape(&iface.url),
                    json_escape(&iface.qr_svg)
                )
            })
            .collect();
        format!(
            r#"{{"enabled":{},"port":{},"pin":"{}","remaining_secs":{},"expires_at_unix":{},"sessions_count":{},"firewall_state":"{}","firewall_message":"{}","interfaces":[{}]}}"#,
            self.enabled,
            self.port,
            json_escape(&self.pin),
            self.remaining_secs,
            self.expires_at_unix,
            self.sessions_count,
            json_escape(&self.firewall_state),
            json_escape(&self.firewall_message),
            interfaces_json.join(",")
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinLoginOutcome {
    Ok { token: String, remaining_secs: u64 },
    InvalidPin { attempts_left: u32 },
    LockedOut { retry_after_secs: u64 },
    Disabled,
}

struct MobileSession {
    token: String,
}

struct PinAttemptState {
    failures: u32,
    locked_until: Option<Instant>,
}

struct ActiveMobileState {
    port: u16,
    pin: String,
    expires_at: Instant,
    expires_at_unix: u64,
    stop_flag: Arc<AtomicBool>,
    sessions: Vec<MobileSession>,
    pin_attempts: HashMap<IpAddr, PinAttemptState>,
}

pub struct MobileLanManager {
    active: Mutex<Option<ActiveMobileState>>,
    port_override: Option<u16>,
}

impl Default for MobileLanManager {
    fn default() -> Self {
        Self::new()
    }
}

impl MobileLanManager {
    pub fn new() -> Self {
        Self {
            active: Mutex::new(None),
            port_override: None,
        }
    }

    #[cfg(test)]
    pub fn new_with_port_override(port: u16) -> Self {
        Self {
            active: Mutex::new(None),
            port_override: Some(port),
        }
    }

    pub fn is_enabled(&self) -> bool {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        expire_if_needed(&mut guard);
        guard.is_some()
    }

    pub fn active_port(&self) -> Option<u16> {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        expire_if_needed(&mut guard);
        guard.as_ref().map(|s| s.port)
    }

    pub fn is_expired_or_disabled(&self) -> bool {
        !self.is_enabled()
    }

    /// Enable the Mobile Wi-Fi LAN listener (replacing any prior session).
    pub fn enable<F>(
        &self,
        ttl_minutes: u64,
        spawn_listener: F,
    ) -> Result<MobileStatusSnapshot, String>
    where
        F: FnOnce(TcpListener, u16, Arc<AtomicBool>) -> Result<(), String>,
    {
        // Stop any existing listener cleanly first.
        self.disable();

        let ttl_mins = ttl_minutes.clamp(MOBILE_MIN_TTL_MINS, MOBILE_MAX_TTL_MINS);
        let (listener, bound_port) = bind_mobile_listener(self.port_override)?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("Không đặt được nonblocking cho cổng Mobile LAN: {e}"))?;

        let pin = generate_six_digit_pin();
        let now = Instant::now();
        let ttl_dur = Duration::from_secs(ttl_mins * 60);
        let expires_at = now + ttl_dur;
        let expires_at_unix = unix_now_secs().saturating_add(ttl_dur.as_secs());
        let stop_flag = Arc::new(AtomicBool::new(false));

        let state = ActiveMobileState {
            port: bound_port,
            pin,
            expires_at,
            expires_at_unix,
            stop_flag: Arc::clone(&stop_flag),
            sessions: Vec::new(),
            pin_attempts: HashMap::new(),
        };
        let snapshot = build_active_snapshot(&state, now);
        {
            let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(state);
        }

        if let Err(err) = spawn_listener(listener, bound_port, Arc::clone(&stop_flag)) {
            stop_flag.store(true, Ordering::SeqCst);
            let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            if guard
                .as_ref()
                .map(|s| Arc::ptr_eq(&s.stop_flag, &stop_flag))
                .unwrap_or(false)
            {
                *guard = None;
            }
            return Err(err);
        }

        Ok(snapshot)
    }

    /// Stop the Mobile Wi-Fi LAN listener and revoke all PINs and sessions.
    pub fn disable(&self) -> bool {
        let prev = {
            let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            guard.take()
        };
        if let Some(state) = prev {
            state.stop_flag.store(true, Ordering::SeqCst);
            true
        } else {
            false
        }
    }

    /// Rotate the 6-digit PIN, disconnecting existing mobile sessions and clearing lockouts.
    pub fn rotate_pin(&self) -> Result<MobileStatusSnapshot, String> {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        expire_if_needed(&mut guard);
        let Some(state) = guard.as_mut() else {
            return Err("Kết nối Điện thoại LAN đang tắt.".to_string());
        };
        state.pin = generate_six_digit_pin();
        state.sessions.clear();
        state.pin_attempts.clear();
        Ok(build_active_snapshot(state, Instant::now()))
    }

    pub fn status(&self) -> MobileStatusSnapshot {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        expire_if_needed(&mut guard);
        match guard.as_ref() {
            Some(state) => build_active_snapshot(state, Instant::now()),
            None => MobileStatusSnapshot::disabled(),
        }
    }

    /// Verify a 6-digit PIN from `peer_ip`, enforcing 5-failure / 5-minute lockout per IP.
    pub fn verify_pin_and_login(&self, peer_ip: IpAddr, pin: &str) -> PinLoginOutcome {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        expire_if_needed(&mut guard);
        let Some(state) = guard.as_mut() else {
            return PinLoginOutcome::Disabled;
        };
        let now = Instant::now();

        // Check existing lockout before inspecting the PIN.
        if let Some(entry) = state.pin_attempts.get_mut(&peer_ip) {
            if let Some(until) = entry.locked_until {
                if now < until {
                    let retry_after_secs = until.duration_since(now).as_secs().max(1);
                    return PinLoginOutcome::LockedOut { retry_after_secs };
                }
                entry.locked_until = None;
                entry.failures = 0;
            }
        }

        let trimmed = pin.trim();
        let format_ok = trimmed.len() == 6 && trimmed.bytes().all(|b| b.is_ascii_digit());
        let pin_ok = format_ok && ct_eq(trimmed.as_bytes(), state.pin.as_bytes());
        if !pin_ok {
            if !state.pin_attempts.contains_key(&peer_ip)
                && state.pin_attempts.len() >= MAX_TRACKED_ATTEMPT_IPS
            {
                state
                    .pin_attempts
                    .retain(|_, v| v.locked_until.map(|u| now < u).unwrap_or(false));
                if state.pin_attempts.len() >= MAX_TRACKED_ATTEMPT_IPS {
                    if let Some(evict_ip) = state.pin_attempts.keys().next().copied() {
                        state.pin_attempts.remove(&evict_ip);
                    }
                }
            }
            let entry = state
                .pin_attempts
                .entry(peer_ip)
                .or_insert(PinAttemptState {
                    failures: 0,
                    locked_until: None,
                });
            entry.failures += 1;
            if entry.failures >= MOBILE_MAX_PIN_FAILURES {
                entry.failures = 0;
                entry.locked_until = Some(now + Duration::from_secs(MOBILE_LOCKOUT_SECS));
                return PinLoginOutcome::LockedOut {
                    retry_after_secs: MOBILE_LOCKOUT_SECS,
                };
            }
            return PinLoginOutcome::InvalidPin {
                attempts_left: MOBILE_MAX_PIN_FAILURES - entry.failures,
            };
        }

        state.pin_attempts.remove(&peer_ip);
        let token = hex_encode(&random_bytes(32));
        if state.sessions.len() >= MOBILE_MAX_SESSIONS {
            state.sessions.remove(0);
        }
        state.sessions.push(MobileSession {
            token: token.clone(),
        });
        let remaining_secs = state.expires_at.saturating_duration_since(now).as_secs();
        PinLoginOutcome::Ok {
            token,
            remaining_secs,
        }
    }

    pub fn verify_session_token(&self, token: &str) -> bool {
        let token = token.trim();
        if token.is_empty() {
            return false;
        }
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        expire_if_needed(&mut guard);
        let Some(state) = guard.as_ref() else {
            return false;
        };
        state
            .sessions
            .iter()
            .any(|s| ct_eq(s.token.as_bytes(), token.as_bytes()))
    }

    pub fn logout_session(&self, token: &str) -> bool {
        let token = token.trim();
        if token.is_empty() {
            return false;
        }
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        expire_if_needed(&mut guard);
        let Some(state) = guard.as_mut() else {
            return false;
        };
        if let Some(pos) = state
            .sessions
            .iter()
            .position(|s| ct_eq(s.token.as_bytes(), token.as_bytes()))
        {
            state.sessions.remove(pos);
            true
        } else {
            false
        }
    }
}

/// Allow only local/LAN/loopback IPv4 peers (including IPv4-mapped IPv6).
pub fn is_allowed_lan_peer(ip: IpAddr) -> bool {
    let v4 = match ip {
        IpAddr::V4(v4) => v4,
        IpAddr::V6(v6) => {
            if v6.is_loopback() {
                return true;
            }
            match v6.to_ipv4_mapped() {
                Some(mapped) => mapped,
                None => return false,
            }
        }
    };
    let [a, b, _, _] = v4.octets();
    v4.is_loopback()
        || v4.is_link_local()
        || a == 10
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 168)
        || (a == 100 && (64..=127).contains(&b))
}

fn expire_if_needed(guard: &mut Option<ActiveMobileState>) {
    if let Some(state) = guard.as_ref() {
        if Instant::now() >= state.expires_at {
            state.stop_flag.store(true, Ordering::SeqCst);
            *guard = None;
        }
    }
}

fn bind_mobile_listener(port_override: Option<u16>) -> Result<(TcpListener, u16), String> {
    if let Some(port) = port_override {
        let listener = TcpListener::bind(("0.0.0.0", port))
            .map_err(|e| format!("Không mở được cổng Mobile LAN {port}: {e}"))?;
        let bound = listener
            .local_addr()
            .map_err(|e| format!("Không đọc được cổng Mobile LAN: {e}"))?
            .port();
        return Ok((listener, bound));
    }
    for port in DEFAULT_MOBILE_HTTP_PORT..=MOBILE_FALLBACK_PORT_END {
        if let Ok(listener) = TcpListener::bind(("0.0.0.0", port)) {
            return Ok((listener, port));
        }
    }
    let listener = TcpListener::bind(("0.0.0.0", 0))
        .map_err(|e| format!("Không mở được cổng HTTP cho Điện thoại LAN: {e}"))?;
    let bound = listener
        .local_addr()
        .map_err(|e| format!("Không đọc được cổng HTTP Mobile LAN: {e}"))?
        .port();
    Ok((listener, bound))
}

/// Unbiased 6-digit numeric PIN using rejection sampling over 32 random bits.
fn generate_six_digit_pin() -> String {
    const LIMIT: u32 = (u32::MAX / 1_000_000) * 1_000_000;
    loop {
        let bytes = random_bytes(4);
        let val = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        if val < LIMIT {
            return format!("{:06}", val % 1_000_000);
        }
    }
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn build_active_snapshot(state: &ActiveMobileState, now: Instant) -> MobileStatusSnapshot {
    let mut ips = local_lan_ipv4s();
    if ips.is_empty() {
        ips.push(Ipv4Addr::LOCALHOST);
    }
    ips.truncate(MAX_QR_INTERFACES);
    let interfaces: Vec<MobileInterface> = ips
        .into_iter()
        .map(|ip| {
            let url = format!("http://{ip}:{}/", state.port);
            let qr_svg = qr::render_svg(&url, 4).unwrap_or_default();
            MobileInterface {
                ip: ip.to_string(),
                url,
                qr_svg,
            }
        })
        .collect();
    let fw = mobile_firewall_status(state.port);
    let remaining_secs = state.expires_at.saturating_duration_since(now).as_secs();
    MobileStatusSnapshot {
        enabled: true,
        port: state.port,
        pin: state.pin.clone(),
        remaining_secs,
        expires_at_unix: state.expires_at_unix,
        sessions_count: state.sessions.len(),
        firewall_state: fw.state.to_string(),
        firewall_message: fw.message,
        interfaces,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_off_enable_lockout_rotate_and_logout() {
        let mgr = MobileLanManager::new_with_port_override(0);
        assert!(!mgr.is_enabled());
        assert!(!mgr.status().enabled);

        let snap = mgr
            .enable(120, |listener, _port, _stop| {
                drop(listener);
                Ok(())
            })
            .expect("enable ok");
        assert!(snap.enabled);
        assert_eq!(snap.pin.len(), 6);
        assert!(snap.pin.bytes().all(|b| b.is_ascii_digit()));
        assert!(!snap.interfaces.is_empty());
        assert!(snap.interfaces[0].qr_svg.contains("<svg "));

        let ip1: IpAddr = "192.168.1.50".parse().unwrap();
        let ip2: IpAddr = "192.168.1.51".parse().unwrap();
        let wrong_pin = if snap.pin == "000000" {
            "111111"
        } else {
            "000000"
        };
        for i in 1..MOBILE_MAX_PIN_FAILURES {
            assert_eq!(
                mgr.verify_pin_and_login(ip1, wrong_pin),
                PinLoginOutcome::InvalidPin {
                    attempts_left: MOBILE_MAX_PIN_FAILURES - i
                }
            );
        }
        assert!(matches!(
            mgr.verify_pin_and_login(ip1, wrong_pin),
            PinLoginOutcome::LockedOut { retry_after_secs } if retry_after_secs >= 295
        ));
        // Even the right PIN is rejected while locked out.
        assert!(matches!(
            mgr.verify_pin_and_login(ip1, &snap.pin),
            PinLoginOutcome::LockedOut { .. }
        ));

        // Another IP can still log in.
        let tok = match mgr.verify_pin_and_login(ip2, &snap.pin) {
            PinLoginOutcome::Ok { token, .. } => token,
            other => panic!("expected Ok, got {other:?}"),
        };
        assert!(mgr.verify_session_token(&tok));

        // Rotate PIN clears sessions and lockouts.
        let rotated = mgr.rotate_pin().expect("rotate ok");
        assert!(!mgr.verify_session_token(&tok));
        let tok2 = match mgr.verify_pin_and_login(ip1, &rotated.pin) {
            PinLoginOutcome::Ok { token, .. } => token,
            other => panic!("expected Ok after rotate, got {other:?}"),
        };
        assert!(mgr.logout_session(&tok2));
        assert!(!mgr.verify_session_token(&tok2));
        assert!(mgr.disable());
        assert!(!mgr.is_enabled());
    }

    #[test]
    fn allowed_lan_peer_accepts_private_and_rejects_public() {
        assert!(is_allowed_lan_peer("127.0.0.1".parse().unwrap()));
        assert!(is_allowed_lan_peer("192.168.100.5".parse().unwrap()));
        assert!(is_allowed_lan_peer("10.1.2.3".parse().unwrap()));
        assert!(is_allowed_lan_peer("172.16.0.10".parse().unwrap()));
        assert!(is_allowed_lan_peer("169.254.1.2".parse().unwrap()));
        assert!(is_allowed_lan_peer("100.64.0.1".parse().unwrap()));
        assert!(!is_allowed_lan_peer("8.8.8.8".parse().unwrap()));
        assert!(!is_allowed_lan_peer("172.32.0.1".parse().unwrap()));
        assert!(!is_allowed_lan_peer("203.0.113.5".parse().unwrap()));
    }
}
