use super::*;

/// Sealed-frame writer: seal + enqueue under one brief mutex (counter order ==
/// wire order), socket IO on a dedicated thread with a write timeout. No lock
/// is held during IO, so a hung write cannot stall the session (C12).
pub(super) struct SessionWriter {
    // Queue plaintext, seal in the writer thread: sealing before enqueue
    // consumed an AEAD counter even when try_send failed on a full queue,
    // desynchronising every following frame and killing the session.
    pub(super) inner: Mutex<mpsc::SyncSender<Vec<u8>>>,
}

/// Lỗi ghi gói đã phân loại: `Full` là tạm thời (hàng đợi 64 khung đang
/// đầy vì thu nhiều tệp — bỏ qua nhịp heartbeat/ảnh này, luồng nền
/// không được chết), `Closed` là phiên đã mất thật.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum WriteQueueError {
    Full,
    Closed(String),
}

impl WriteQueueError {
    pub(super) fn into_string(self) -> String {
        match self {
            WriteQueueError::Full => {
                "Hàng đợi ghi TCP đầy hoặc đã đóng (mất phiên)".to_string()
            }
            WriteQueueError::Closed(msg) => msg,
        }
    }
}

impl SessionWriter {
    pub(super) fn sender(&self) -> Result<mpsc::SyncSender<Vec<u8>>, String> {
        self.inner
            .lock()
            .map(|guard| guard.clone())
            .map_err(|_| "Khóa luồng ghi TCP bị lỗi (poisoned)".to_string())
    }

    pub(super) fn encode_checked(packet: &AgentPacket) -> Result<Vec<u8>, String> {
        let plaintext = packet.encode();
        // Khung đã mã hóa = plaintext + 16 byte thẻ AEAD; vượt giới hạn
        // khung thì từ chối ngay tại đây thay vì để writer chết giữa
        // chừng và shutdown socket (đứt phiên không ack).
        if plaintext.len() + 16 > MAX_FRAME_BYTES {
            return Err(format!(
                "Gói tin {} bytes vượt giới hạn khung {} bytes nên không gửi được",
                plaintext.len(),
                MAX_FRAME_BYTES
            ));
        }
        Ok(plaintext)
    }

    pub(super) fn write_packet(&self, packet: &AgentPacket) -> Result<(), String> {
        self.write_packet_classified(packet)
            .map_err(WriteQueueError::into_string)
    }

    pub(super) fn write_packet_classified(
        &self,
        packet: &AgentPacket,
    ) -> Result<(), WriteQueueError> {
        let plaintext = Self::encode_checked(packet).map_err(WriteQueueError::Closed)?;
        let sender = self.sender().map_err(WriteQueueError::Closed)?;
        match sender.try_send(plaintext) {
            Ok(()) => Ok(()),
            Err(mpsc::TrySendError::Full(_)) => Err(WriteQueueError::Full),
            Err(mpsc::TrySendError::Disconnected(_)) => Err(WriteQueueError::Closed(
                "Hàng đợi ghi TCP đã đóng (mất phiên)".to_string(),
            )),
        }
    }

    /// Gửi có backpressure: hàng đợi đầy thì chờ (có hạn) thay vì lỗi
    /// ngay. Dùng cho FileCollected/ack thu bài để >64 tệp không rớt
    /// kết nối. Không giữ mutex hàng đợi trong lúc chờ.
    pub(super) fn write_packet_blocking(
        &self,
        packet: &AgentPacket,
        timeout: Duration,
    ) -> Result<(), String> {
        let mut plaintext = Self::encode_checked(packet)?;
        let sender = self.sender()?;
        let deadline = Instant::now() + timeout;
        loop {
            match sender.try_send(plaintext) {
                Ok(()) => return Ok(()),
                Err(mpsc::TrySendError::Full(returned)) => {
                    plaintext = returned;
                    if Instant::now() >= deadline {
                        return Err(
                            "Hàng đợi ghi TCP đầy quá lâu khi gửi tệp thu bài (mất phiên)"
                                .to_string(),
                        );
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    return Err("Hàng đợi ghi TCP đã đóng (mất phiên)".to_string());
                }
            }
        }
    }
}

pub(super) fn write_packet_blocking(
    writer: &Arc<SessionWriter>,
    packet: &AgentPacket,
) -> Result<(), String> {
    writer.write_packet_blocking(packet, COLLECT_SEND_TIMEOUT)
}

/// Spawn the writer thread owning the write half of the socket. On write
/// error it shuts the socket down so the reader wakes up immediately.
pub(super) fn spawn_writer(
    mut write_stream: TcpStream,
    mut session: SecureSession,
) -> (Arc<SessionWriter>, thread::JoinHandle<()>) {
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(WRITER_QUEUE_CAPACITY);
    let handle = thread::Builder::new()
        .name("qlpm-agent-writer".to_string())
        .spawn(move || {
            while let Ok(plaintext) = rx.recv() {
                let sealed = session.seal(&plaintext);
                if write_frame(&mut write_stream, &sealed).is_err()
                    || write_stream.flush().is_err()
                {
                    let _ = write_stream.shutdown(std::net::Shutdown::Both);
                    break;
                }
            }
        })
        .expect("spawn writer thread");
    (
        Arc::new(SessionWriter {
            inner: Mutex::new(tx),
        }),
        handle,
    )
}

/// RAII dọn phiên: mọi đường thoát của `run_agent_session_with_options`
/// (kể cả `?` khi ghi TCP lỗi giữa vòng lệnh) đều dừng luồng nền, gỡ
/// callback điểm danh/bong bóng + mở khóa khẩn cấp, thả phím/chuột điều
/// khiển từ xa và đóng writer — học sinh không bị kẹt cửa sổ/callback
/// trỏ vào socket đã chết. Khai báo TRƯỚC `writer` để bản sao writer
/// của hàm được thả trước khi guard join luồng writer.
pub(super) struct SessionCleanupGuard {
    pub(super) execute_os_actions: bool,
    pub(super) stop_bg: Option<Arc<AtomicBool>>,
    pub(super) bg_handle: Option<thread::JoinHandle<()>>,
    pub(super) screen_lock: Option<Arc<ScreenLockController>>,
    pub(super) writer: Option<Arc<SessionWriter>>,
    pub(super) writer_handle: Option<thread::JoinHandle<()>>,
    pub(super) read_stream: Option<TcpStream>,
}

impl SessionCleanupGuard {
    pub(super) fn new(execute_os_actions: bool) -> Self {
        Self {
            execute_os_actions,
            stop_bg: None,
            bg_handle: None,
            screen_lock: None,
            writer: None,
            writer_handle: None,
            read_stream: None,
        }
    }
}

impl Drop for SessionCleanupGuard {
    fn drop(&mut self) {
        if let Some(stop_bg) = &self.stop_bg {
            stop_bg.store(true, Ordering::SeqCst);
        }
        if let Some(handle) = self.bg_handle.take() {
            let _ = handle.join();
        }
        if let Some(screen_lock) = &self.screen_lock {
            screen_lock.clear_on_emergency_unlock();
        }
        classroom_ui::clear_session_callbacks(self.execute_os_actions);
        crate::broadcast_viewer::shared_viewer().stop();
        if self.execute_os_actions {
            // Tránh kẹt phím bổ trợ/nút chuột nếu mất kết nối giữa tổ hợp phím.
            remote_input::release_all_inputs();
        }
        if let Some(read_stream) = &self.read_stream {
            let _ = read_stream.shutdown(std::net::Shutdown::Both);
        }
        // Thả bản sao writer của guard (callback đã gỡ, luồng nền đã
        // join, bản sao của hàm đã thả trước guard) để hàng đợi đóng
        // và luồng writer kết thúc.
        drop(self.writer.take());
        if let Some(handle) = self.writer_handle.take() {
            let _ = handle.join();
        }
    }
}

pub(super) fn write_packet(writer: &Arc<SessionWriter>, packet: &AgentPacket) -> Result<(), String> {
    writer.write_packet(packet)
}

/// Callback cho bong bóng/panel: gửi StudentEvent qua writer của phiên này.
pub(super) fn event_sender(writer: &Arc<SessionWriter>) -> classroom_ui::EventSender {
    let writer = Arc::clone(writer);
    Arc::new(move |kind: u8, text: String| {
        let (kind, text) = classroom_ui::validate_student_event(kind, &text)?;
        // Giáo viên chưa mở/đã đóng chat thì agent từ chối gửi tin nhắn,
        // kể cả khi panel cũ còn mở trên máy học sinh. Giơ tay luôn được.
        classroom_ui::ensure_can_send_event(kind)?;
        write_packet(&writer, &AgentPacket::StudentEvent { kind, text })
    })
}
