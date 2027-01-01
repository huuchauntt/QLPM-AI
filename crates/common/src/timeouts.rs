//! Hạn chờ socket dùng chung cho máy giáo viên, máy trạm và bộ cài.
//!
//! Trước v1.7.4 ba phía tự đặt số riêng: máy giáo viên chờ bắt tay
//! 30 giây, máy trạm chờ từng gói bắt tay 10 giây, bộ cài kiểm tra
//! kết nối chờ 5 giây và ghép nối chờ 10 giây. Máy giáo viên bận
//! (nhiều máy cùng vào, kiểm tra mã ghép nối PBKDF2) trả lời chậm
//! hơn 5–10 giây là phía học sinh bỏ cuộc trước, báo lỗi sai lệch
//! trong khi máy giáo viên vẫn đang chờ đúng phiên đó.
//!
//! Phân tầng một nguồn sự thật duy nhất:
//! - Mở TCP trong LAN: [`TCP_CONNECT_TIMEOUT`] (5 giây) — sai địa
//!   chỉ/tường lửa thì hỏng nhanh để thử lại, không treo giao diện.
//! - Toàn bộ bắt tay xác thực (Challenge → Hello/PairingClaim →
//!   Welcome/PairingResult): [`HANDSHAKE_TIMEOUT`] (30 giây) tính
//!   TỔNG từ lúc kết nối xong, khớp hạn máy giáo viên chờ gói đầu
//!   tiên. Không phải 30 giây cho từng gói (cộng dồn thành 60+).
//! - Một lần ghi socket: [`SOCKET_WRITE_TIMEOUT`] (10 giây) hai phía.
//! - Phiên đã xác thực không có khung/heartbeat:
//!   [`SESSION_IDLE_TIMEOUT`] (30 giây) hai phía.

use crate::protocol::MAX_FRAME_BYTES;
use std::io::{self, Read};
use std::net::TcpStream;
use std::time::{Duration, Instant};

/// Mở kết nối TCP tới máy giáo viên trong LAN.
pub const TCP_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Tổng hạn chờ bắt tay xác thực, dùng chung cả ba phía.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
/// Hạn chờ một lần ghi socket (hai phía như nhau).
pub const SOCKET_WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// Phiên đã xác thực im lặng quá lâu thì coi như đã đứt (hai phía).
pub const SESSION_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// Thời gian còn lại tới `deadline`; `None` khi đã quá hạn.
pub fn remaining_until(deadline: Instant) -> Option<Duration> {
    deadline.checked_duration_since(Instant::now())
}

/// Hạn ghi cho một lần ghi trong lúc bắt tay: không vượt quá
/// [`SOCKET_WRITE_TIMEOUT`] và không vượt quá thời gian còn lại của
/// tổng hạn bắt tay. `None` khi tổng hạn đã hết.
pub fn handshake_write_timeout(deadline: Instant) -> Option<Duration> {
    remaining_until(deadline).map(|left| left.min(SOCKET_WRITE_TIMEOUT))
}

/// Đọc một khung `[u32 độ dài][nội dung]` với hạn chót TỔNG.
///
/// Khác `set_read_timeout` đặt một lần (hạn tính lại sau mỗi lần đọc
/// được vài byte, đối tác gửi nhỏ giọt kéo dài vô hạn), hàm này tính
/// lại thời gian còn lại trước mỗi lần đọc nên tổng thời gian đọc
/// khung không vượt quá `deadline`. Quá hạn trả lỗi loại
/// [`io::ErrorKind::TimedOut`] để phía gọi báo đúng "quá X giây"
/// thay vì lỗi đọc chung chung.
pub fn read_frame_before_deadline(
    stream: &mut TcpStream,
    deadline: Instant,
) -> io::Result<Vec<u8>> {
    let mut len_buf = [0u8; 4];
    read_exact_before_deadline(stream, &mut len_buf, deadline)?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("khung dữ liệu quá lớn: {len} bytes"),
        ));
    }
    let mut buf = vec![0u8; len];
    read_exact_before_deadline(stream, &mut buf, deadline)?;
    Ok(buf)
}

fn read_exact_before_deadline(
    stream: &mut TcpStream,
    mut buf: &mut [u8],
    deadline: Instant,
) -> io::Result<()> {
    while !buf.is_empty() {
        let left = remaining_until(deadline).ok_or_else(|| {
            io::Error::new(io::ErrorKind::TimedOut, "quá hạn chờ dữ liệu bắt tay")
        })?;
        stream.set_read_timeout(Some(left))?;
        match stream.read(buf) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "kết nối đã đóng giữa chừng",
                ));
            }
            Ok(n) => {
                let tmp = buf;
                buf = &mut tmp[n..];
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                // Socket báo hết hạn đọc của lần đọc này; nếu tổng
                // hạn cũng đã hết thì đây là quá hạn bắt tay thật.
                if remaining_until(deadline).is_none() {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "quá hạn chờ dữ liệu bắt tay",
                    ));
                }
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Lỗi đọc khung có phải quá hạn chờ không (để báo đúng nguyên nhân).
pub fn is_timeout_error(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::write_frame;
    use std::io::Write;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn tiers_are_consistent_and_bounded() {
        assert_eq!(TCP_CONNECT_TIMEOUT, Duration::from_secs(5));
        assert_eq!(HANDSHAKE_TIMEOUT, Duration::from_secs(30));
        assert_eq!(SOCKET_WRITE_TIMEOUT, Duration::from_secs(10));
        assert_eq!(SESSION_IDLE_TIMEOUT, HANDSHAKE_TIMEOUT);
        // Mở TCP hỏng nhanh hơn bắt tay; ghi không chiếm hết hạn bắt tay.
        assert!(TCP_CONNECT_TIMEOUT < HANDSHAKE_TIMEOUT);
        assert!(SOCKET_WRITE_TIMEOUT < HANDSHAKE_TIMEOUT);
    }

    #[test]
    fn remaining_and_write_timeout_shrink_to_deadline() {
        let deadline = Instant::now() + Duration::from_secs(30);
        let left = remaining_until(deadline).unwrap();
        assert!(left <= Duration::from_secs(30) && left > Duration::from_secs(29));
        assert_eq!(
            handshake_write_timeout(deadline),
            Some(SOCKET_WRITE_TIMEOUT),
            "còn nhiều thời gian: ghi theo tầng 10 giây"
        );
        let soon = Instant::now() + Duration::from_millis(300);
        let write = handshake_write_timeout(soon).unwrap();
        assert!(
            write <= Duration::from_millis(300),
            "ghi không vượt tổng hạn"
        );
        let past = Instant::now() - Duration::from_secs(1);
        assert_eq!(remaining_until(past), None);
        assert_eq!(handshake_write_timeout(past), None);
    }

    #[test]
    fn frame_read_within_deadline_and_timeout_when_peer_stalls() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut first, _) = listener.accept().unwrap();
            write_frame(&mut first, b"challenge").unwrap();
            first.flush().unwrap();
            // Kết nối thứ hai: nhận rồi im lặng (máy giáo viên bận/treo).
            let (_second, _) = listener.accept().unwrap();
            thread::sleep(Duration::from_millis(900));
        });

        let mut stream = TcpStream::connect(addr).unwrap();
        let frame =
            read_frame_before_deadline(&mut stream, Instant::now() + Duration::from_secs(5))
                .unwrap();
        assert_eq!(frame, b"challenge");
        drop(stream);

        let mut stalled = TcpStream::connect(addr).unwrap();
        let started = Instant::now();
        let err =
            read_frame_before_deadline(&mut stalled, Instant::now() + Duration::from_millis(250))
                .unwrap_err();
        assert!(is_timeout_error(&err), "{err}");
        assert!(
            started.elapsed() < Duration::from_millis(800),
            "phải bỏ cuộc đúng hạn chót, không treo theo đối tác: {:?}",
            started.elapsed()
        );
        server.join().unwrap();
    }

    #[test]
    fn trickling_peer_cannot_extend_total_deadline() {
        // Đối tác gửi 1 byte mỗi 120 ms: hạn đọc từng lần (nếu đặt
        // 250 ms cố định) không bao giờ chạm, nhưng hạn chót tổng
        // 350 ms vẫn phải cắt.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut peer, _) = listener.accept().unwrap();
            for byte in [0u8, 0, 0, 5, b'a', b'b', b'c', b'd', b'e'] {
                if peer.write_all(&[byte]).is_err() {
                    break;
                }
                let _ = peer.flush();
                thread::sleep(Duration::from_millis(120));
            }
        });
        let mut stream = TcpStream::connect(addr).unwrap();
        let started = Instant::now();
        let err =
            read_frame_before_deadline(&mut stream, Instant::now() + Duration::from_millis(350))
                .unwrap_err();
        assert!(is_timeout_error(&err), "{err}");
        assert!(started.elapsed() < Duration::from_millis(800));
        drop(stream);
        server.join().unwrap();
    }
}
