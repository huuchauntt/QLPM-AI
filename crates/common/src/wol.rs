//! Wake-on-LAN (WOL) Magic Packet generator and UDP broadcast sender.

use std::net::UdpSocket;

/// Parse a MAC address in `AA:BB:CC:DD:EE:FF` or `AA-BB-CC-DD-EE-FF` format.
pub fn parse_mac(mac_str: &str) -> Result<[u8; 6], String> {
    let cleaned: Vec<&str> = mac_str
        .trim()
        .split(|c| c == ':' || c == '-')
        .filter(|s| !s.is_empty())
        .collect();
    if cleaned.len() != 6 {
        return Err(format!("Địa chỉ MAC không hợp lệ: '{mac_str}'"));
    }
    let mut mac = [0u8; 6];
    for (i, part) in cleaned.iter().enumerate() {
        mac[i] = u8::from_str_radix(part, 16)
            .map_err(|_| format!("Byte MAC không hợp lệ '{part}' trong '{mac_str}'"))?;
    }
    Ok(mac)
}

/// Build the standard 102-byte Wake-on-LAN Magic Packet (6x 0xFF + 16x MAC).
pub fn build_magic_packet(mac: [u8; 6]) -> [u8; 102] {
    let mut packet = [0u8; 102];
    for b in &mut packet[..6] {
        *b = 0xFF;
    }
    for i in 0..16 {
        let start = 6 + i * 6;
        packet[start..start + 6].copy_from_slice(&mac);
    }
    packet
}

/// Broadcast a Wake-on-LAN Magic Packet on the LAN (UDP ports 9 and 7).
pub fn send_magic_packet(mac_str: &str, broadcast_ip: &str) -> Result<usize, String> {
    let mac = parse_mac(mac_str)?;
    let packet = build_magic_packet(mac);
    let socket =
        UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("Không mở được UDP socket: {e}"))?;
    socket
        .set_broadcast(true)
        .map_err(|e| format!("Không bật được quyền UDP broadcast: {e}"))?;

    let mut sent = 0usize;
    for port in [9u16, 7u16] {
        let target = format!("{broadcast_ip}:{port}");
        if socket.send_to(&packet, &target).is_ok() {
            sent += 1;
        }
    }
    if sent == 0 {
        return Err(format!("Không gửi được gói Wake-on-LAN tới {broadcast_ip}"));
    }
    Ok(sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_exact_102_byte_magic_packet() {
        let mac = parse_mac("AA:BB:CC:DD:EE:FF").unwrap();
        let pkt = build_magic_packet(mac);
        assert_eq!(pkt.len(), 102);
        assert_eq!(&pkt[..6], &[0xFF; 6]);
        for i in 0..16 {
            assert_eq!(&pkt[6 + i * 6..12 + i * 6], &mac);
        }
    }

    #[test]
    fn parses_hyphen_mac_and_rejects_invalid() {
        assert_eq!(
            parse_mac("00-11-22-33-44-55").unwrap(),
            [0x00, 0x11, 0x22, 0x33, 0x44, 0x55]
        );
        assert!(parse_mac("ZZ:11:22:33:44:55").is_err());
        assert!(parse_mac("00:11:22").is_err());
    }
}
