    use super::*;
    use std::net::TcpListener;

    /// `classroom_ui` state (check-in window, bubble, chat toggle) is a
    /// process-wide global, and every finished agent session resets it via
    /// `clear_session_callbacks`. Session e2e tests therefore must not run
    /// in parallel: a neighbouring test ending its session between two
    /// packets would clear check-in/chat state mid-assertion (timing
    /// dependent, far more likely on a multi-core Windows CI runner than
    /// on a dev box). Serialize the session tests; assertions unchanged.
    static SESSION_TEST_LOCK: Mutex<()> = Mutex::new(());

    fn session_test_guard() -> std::sync::MutexGuard<'static, ()> {
        SESSION_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn temp_session_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("qlpm_net_test_{tag}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    const TEST_SECRET: &str = "test-room-secret-0123456789abcdef";

    /// Minimal authenticated teacher stub: Challenge -> verify Hello proof ->
    /// Welcome with teacher proof -> sealed frames both ways.
    struct StubTeacher {
        conn: TcpStream,
        session: SecureSession,
    }

    impl StubTeacher {
        fn handshake(mut conn: TcpStream, accepted: bool) -> Self {
            let server_nonce = hex_encode(&random_bytes(16));
            TeacherPacket::Challenge {
                server_nonce: server_nonce.clone(),
            }
            .write_to(&mut conn)
            .unwrap();
            let hello_raw = read_frame(&mut conn).unwrap();
            assert_eq!(
                qlpm_common::wire::hello_capabilities(&hello_raw),
                advertised_capabilities(),
                "agent must advertise current capabilities in Hello (H.264 only with a real decoder)"
            );
            let (machine_id, agent_nonce) = match AgentPacket::decode(&hello_raw).unwrap() {
                AgentPacket::Hello {
                    machine_id,
                    agent_nonce,
                    proof,
                    ..
                } => {
                    assert_eq!(
                        proof,
                        agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, &machine_id),
                        "agent proof must verify"
                    );
                    (machine_id, agent_nonce)
                }
                other => panic!("Expected Hello, got {other:?}"),
            };
            TeacherPacket::Welcome {
                accepted,
                message: if accepted {
                    "Chào mừng vào phòng máy".to_string()
                } else {
                    "Sai mã phòng".to_string()
                },
                thumb_interval_ms: 2500,
                proof: teacher_proof(TEST_SECRET, &agent_nonce, &server_nonce, &machine_id),
                server_nonce: server_nonce.clone(),
            }
            .write_to(&mut conn)
            .unwrap();
            let session = SecureSession::new(TEST_SECRET, &agent_nonce, &server_nonce, true);
            Self { conn, session }
        }

        fn send(&mut self, packet: TeacherPacket) {
            let sealed = self.session.seal(&packet.encode());
            write_frame(&mut self.conn, &sealed).unwrap();
            self.conn.flush().unwrap();
        }

        fn read(&mut self) -> AgentPacket {
            let sealed = read_frame(&mut self.conn).unwrap();
            let plaintext = self.session.open(&sealed).unwrap();
            AgentPacket::decode(&plaintext).unwrap()
        }
    }

    fn fresh_beacon(nonce_byte: u8) -> TeacherBeacon {
        TeacherBeacon {
            tcp_port: 45450,
            teacher_label: "Phòng Tin học A1".to_string(),
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            nonce_hex: hex_encode(&[nonce_byte; 16]),
        }
    }

    #[test]
    fn discover_only_trusts_signed_fresh_non_replayed_beacons() {
        // Some sandboxes forbid UDP sends entirely; skip there (the test
        // still runs on Windows/CI where discovery actually operates).
        {
            let probe_rx = UdpSocket::bind("127.0.0.1:0").unwrap();
            let probe_port = probe_rx.local_addr().unwrap().port();
            let probe_tx = UdpSocket::bind("127.0.0.1:0").unwrap();
            if probe_tx.send_to(b"probe", ("127.0.0.1", probe_port)).is_err() {
                eprintln!("skipping discovery test: UDP send not permitted here");
                return;
            }
        }
        let probe = UdpSocket::bind("127.0.0.1:0").unwrap();
        let udp_port = probe.local_addr().unwrap().port();
        drop(probe);

        // Phase 1: unsigned/wrong-secret noise, then the real signed beacon.
        let sender_handle = thread::spawn(move || {
            let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
            let wrong_secret =
                fresh_beacon(1).encode_with_secret("another-secret-0123456789abcdef");
            let target = fresh_beacon(2).encode_with_secret(TEST_SECRET);
            for _ in 0..300 {
                thread::sleep(Duration::from_millis(15));
                let _ = sender.send_to(b"QLPM-AI-TEACHER-V1|phongmay|45450|Fake", ("127.0.0.1", udp_port));
                let _ = sender.send_to(wrong_secret.as_bytes(), ("127.0.0.1", udp_port));
                let _ = sender.send_to(target.as_bytes(), ("127.0.0.1", udp_port));
            }
        });

        let mut seen = HashSet::new();
        let discovered =
            discover_teacher_lan(TEST_SECRET, udp_port, Duration::from_secs(5), &mut seen)
                .unwrap();
        assert_eq!(discovered.0, "127.0.0.1");
        assert_eq!(discovered.1, 45450);
        assert_eq!(seen.len(), 1);
        let _ = sender_handle.join();

        // Phase 2: replaying the exact same beacon (same nonce) is rejected.
        let replay_handle = thread::spawn(move || {
            let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
            let replay = fresh_beacon(2).encode_with_secret(TEST_SECRET);
            for _ in 0..60 {
                thread::sleep(Duration::from_millis(15));
                let _ = sender.send_to(replay.as_bytes(), ("127.0.0.1", udp_port));
            }
        });
        let replayed =
            discover_teacher_lan(TEST_SECRET, udp_port, Duration::from_millis(400), &mut seen);
        assert!(replayed.is_err(), "replayed beacon nonce must be rejected");
        let _ = replay_handle.join();
    }

    #[test]
    fn run_agent_session_returns_err_when_teacher_rejects_welcome() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let workdir = temp_session_dir("reject");

        let server = thread::spawn(move || {
            let (conn, _) = listener.accept().unwrap();
            let _teacher = StubTeacher::handshake(conn, false);
        });

        let err = run_agent_session(
            &addr,
            TEST_SECRET,
            "MAY-09",
            "Học Sinh Test",
            "AA:BB:CC:DD:EE:09",
            &workdir,
            None,
        )
        .unwrap_err();
        assert!(err.contains("Sai mã phòng"), "unexpected error: {err}");

        server.join().unwrap();
        let _ = fs::remove_dir_all(&workdir);
    }

    #[test]
    fn run_agent_session_rejects_fake_teacher_with_bad_proof() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let workdir = temp_session_dir("fake_teacher");

        let server = thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let server_nonce = hex_encode(&random_bytes(16));
            TeacherPacket::Challenge {
                server_nonce: server_nonce.clone(),
            }
            .write_to(&mut conn)
            .unwrap();
            let _hello = AgentPacket::read_from(&mut conn).unwrap();
            // Impostor does not know the secret: proof is garbage.
            TeacherPacket::Welcome {
                accepted: true,
                message: "Tin tôi đi".to_string(),
                thumb_interval_ms: 2500,
                server_nonce,
                proof: "00".repeat(32),
            }
            .write_to(&mut conn)
            .unwrap();
        });

        let err = run_agent_session(
            &addr,
            TEST_SECRET,
            "MAY-09",
            "Học Sinh Test",
            "AA:BB:CC:DD:EE:09",
            &workdir,
            None,
        )
        .unwrap_err();
        assert!(err.contains("Xác thực máy giáo viên thất bại"), "unexpected: {err}");

        server.join().unwrap();
        let _ = fs::remove_dir_all(&workdir);
    }

    #[test]
    fn run_agent_session_executes_every_teacher_command_genuinely() {
        let _session_guard = session_test_guard();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let workdir = temp_session_dir("full_e2e");

        fs::create_dir_all(workdir.join("Desktop")).unwrap();
        fs::create_dir_all(workdir.join("NopBai")).unwrap();
        fs::write(workdir.join("Desktop").join("Word.lnk"), b"shortcut").unwrap();
        fs::write(workdir.join("Desktop").join("rac_game.txt"), b"temp_junk").unwrap();
        fs::write(workdir.join("NopBai").join("bai_lam.py"), b"print('xin chao')").unwrap();

        let server = thread::spawn(move || {
            let (conn, _) = listener.accept().unwrap();
            // 1. Authenticated handshake (Challenge/Hello/Welcome + proofs),
            //    then every frame is sealed.
            let mut teacher = StubTeacher::handshake(conn, true);

            // 2. Initial Heartbeat + JPEG ScreenThumb (480x270)
            assert!(matches!(
                teacher.read(),
                AgentPacket::Heartbeat { locked: false, .. }
            ));
            let initial_thumb = match teacher.read() {
                AgentPacket::ScreenThumb {
                    width,
                    height,
                    format,
                    image_bytes,
                } => {
                    assert_eq!((width, height), (480, 270));
                    assert_eq!(format, "jpeg");
                    assert_eq!(&image_bytes[0..2], &[0xFF, 0xD8]);
                    image_bytes
                }
                other => panic!("Expected initial ScreenThumb, got {other:?}"),
            };

            // Trạng thái khóa USB thật ban đầu (chưa khóa ở workdir mới).
            assert!(matches!(
                teacher.read(),
                AgentPacket::UsbLockStatus { locked: false, .. }
            ));

            // 3. RequestThumb
            teacher.send(TeacherPacket::RequestThumb { request_id: 1 });
            assert!(matches!(
                teacher.read(),
                AgentPacket::ScreenThumb { .. }
            ));
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 1, ok: true, .. }
            ));

            // 4. LaunchApp (Scratch)
            teacher.send(TeacherPacket::LaunchApp {
                request_id: 2,
                program: "scratch".to_string(),
                args: vec![],
                maximize: true,
            });
            match teacher.read() {
                AgentPacket::Heartbeat {
                    active_app,
                    running_apps,
                    ..
                } => {
                    assert_eq!(active_app, "Scratch 3.exe");
                    assert!(running_apps.iter().any(|p| p == "Scratch 3.exe"));
                }
                other => panic!("Expected Heartbeat after LaunchApp, got {other:?}"),
            }
            let scratch_thumb = match teacher.read() {
                AgentPacket::ScreenThumb { image_bytes, .. } => image_bytes,
                other => panic!("Expected ScreenThumb after LaunchApp, got {other:?}"),
            };
            assert!(
                scratch_thumb != initial_thumb,
                "Scratch thumbnail should differ from initial desktop thumbnail"
            );
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 2, ok: true, .. }
            ));

            // 5. LaunchApp (Word) + CloseApp (winword.exe)
            teacher.send(TeacherPacket::LaunchApp {
                request_id: 3,
                program: "word".to_string(),
                args: vec![],
                maximize: false,
            });
            let _ = teacher.read();
            let _ = teacher.read();
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 3, ok: true, .. }
            ));

            teacher.send(TeacherPacket::CloseApp {
                request_id: 4,
                process_name: "winword.exe".to_string(),
                force: true,
            });
            match teacher.read() {
                AgentPacket::Heartbeat { running_apps, .. } => {
                    assert!(!running_apps.iter().any(|p| p.eq_ignore_ascii_case("winword.exe")));
                }
                other => panic!("Expected Heartbeat after CloseApp, got {other:?}"),
            }
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 4, ok: true, .. }
            ));

            // 6. CloseAllStudentApps
            teacher.send(TeacherPacket::CloseAllStudentApps {
                request_id: 5,
                extra_preserve: vec![],
                force: true,
            });
            match teacher.read() {
                AgentPacket::Heartbeat {
                    active_app,
                    running_apps,
                    ..
                } => {
                    assert_eq!(active_app, "Desktop sạch");
                    assert_eq!(running_apps, vec!["MayTram.exe", "explorer.exe"]);
                }
                other => panic!("Expected Heartbeat after CloseAllStudentApps, got {other:?}"),
            }
            assert!(matches!(
                teacher.read(),
                AgentPacket::ScreenThumb { .. }
            ));
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 5, ok: true, .. }
            ));

            // 7. ClearDesktop
            teacher.send(TeacherPacket::ClearDesktop {
                request_id: 6,
                archive_first: true,
                preserve_shortcuts: true,
            });
            match teacher.read() {
                AgentPacket::ActionAck {
                    request_id: 6,
                    ok: true,
                    summary,
                } => {
                    assert!(summary.contains("cleaned_count=1"));
                    assert!(summary.contains("preserved_count=1"));
                }
                other => panic!("Expected ClearDesktop ActionAck, got {other:?}"),
            }

            // 8. PushFile
            teacher.send(TeacherPacket::PushFile {
                request_id: 7,
                dest_subdir: "BaiTap".to_string(),
                filename: "De_Thi.txt".to_string(),
                data: b"Cau 1: Lap trinh Rust".to_vec(),
                open_mode: PUSH_OPEN_NONE,
                open_subdir: String::new(),
            });
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 7, ok: true, .. }
            ));

            // 9. CollectFiles
            teacher.send(TeacherPacket::CollectFiles {
                request_id: 8,
                source_dir: "NopBai".to_string(),
                max_bytes: 1024 * 1024,
            });
            match teacher.read() {
                AgentPacket::FileCollected {
                    request_id: 8,
                    relative_path,
                    data,
                } => {
                    assert_eq!(relative_path, "bai_lam.py");
                    assert_eq!(data, b"print('xin chao')");
                }
                other => panic!("Expected FileCollected, got {other:?}"),
            }
            match teacher.read() {
                AgentPacket::ActionAck {
                    request_id: 8,
                    ok: true,
                    summary,
                } => {
                    assert!(summary.contains("1 tệp"));
                    assert!(summary.contains("17 bytes"));
                }
                other => panic!("Expected CollectFiles ActionAck, got {other:?}"),
            }

            // 10. Power
            teacher.send(TeacherPacket::Power {
                request_id: 9,
                mode: 1,
                delay_secs: 30,
                reason: "Hết giờ thực hành".to_string(),
            });
            match teacher.read() {
                AgentPacket::ActionAck {
                    request_id: 9,
                    ok: true,
                    summary,
                } => {
                    assert!(summary.contains("shutdown.exe"));
                }
                other => panic!("Expected Power ActionAck, got {other:?}"),
            }

            // 11. SetHardInternetLock (enable + disable rollback)
            teacher.send(TeacherPacket::SetHardInternetLock {
                request_id: 10,
                enabled: true,
                teacher_lan_subnet: "AUTO".to_string(),
            });
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 10, ok: true, .. }
            ));

            teacher.send(TeacherPacket::SetHardInternetLock {
                request_id: 11,
                enabled: false,
                teacher_lan_subnet: "AUTO".to_string(),
            });
            match teacher.read() {
                AgentPacket::ActionAck {
                    request_id: 11,
                    ok: true,
                    summary,
                } => {
                    assert!(summary.contains("gỡ"));
                }
                other => panic!("Expected rollback ActionAck, got {other:?}"),
            }

            // 12. SetScreenLock
            teacher.send(TeacherPacket::SetScreenLock {
                request_id: 12,
                locked: true,
                message: "Tập trung nghe giảng".to_string(),
            });
            assert!(matches!(
                teacher.read(),
                AgentPacket::Heartbeat { locked: true, .. }
            ));
            let locked_thumb = match teacher.read() {
                AgentPacket::ScreenThumb { image_bytes, .. } => image_bytes,
                other => panic!("Expected ScreenThumb after SetScreenLock, got {other:?}"),
            };
            assert!(
                locked_thumb != initial_thumb,
                "Locked thumbnail should differ from initial desktop thumbnail"
            );
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 12, ok: true, .. }
            ));

            // 13. SetStreamMode -> HD 1280x720
            teacher.send(TeacherPacket::SetStreamMode {
                request_id: 13,
                hd: true,
                width: 1280,
                height: 720,
                interval_ms: 700,
                quality: 72,
            });
            match teacher.read() {
                AgentPacket::ScreenThumb {
                    width,
                    height,
                    format,
                    image_bytes,
                } => {
                    assert_eq!((width, height), (1280, 720));
                    assert_eq!(format, "jpeg");
                    assert_eq!(&image_bytes[0..2], &[0xFF, 0xD8]);
                }
                other => panic!("Expected HD ScreenThumb, got {other:?}"),
            }
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 13, ok: true, .. }
            ));

            // 14. RequestCheckIn
            teacher.send(TeacherPacket::RequestCheckIn {
                request_id: 14,
                prompt: "Nhập tên học sinh".to_string(),
            });
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 14, ok: true, .. }
            ));

            // 15. SetUsbLock khóa rồi mở (dry-run: trạng thái bền vững +
            // gói UsbLockStatus trước ack).
            teacher.send(TeacherPacket::SetUsbLock {
                request_id: 15,
                locked: true,
            });
            assert!(matches!(
                teacher.read(),
                AgentPacket::UsbLockStatus { locked: true, .. }
            ));
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 15, ok: true, .. }
            ));

            // 16. DeleteCollectedFiles (pha 2 kiểm tra): xóa đúng tệp đã
            // thu, traversal bị từ chối nên ack ok=false một phần.
            teacher.send(TeacherPacket::DeleteCollectedFiles {
                request_id: 16,
                source_dir: "NopBai".to_string(),
                relative_paths: vec![
                    "bai_lam.py".to_string(),
                    "../Desktop/Word.lnk".to_string(),
                ],
                checks: vec![
                    (
                        b"print('xin chao')".len() as u64,
                        hex_encode(&qlpm_common::crypto::sha256(b"print('xin chao')")),
                    ),
                    (0, hex_encode(&qlpm_common::crypto::sha256(b""))),
                ],
            });
            match teacher.read() {
                AgentPacket::ActionAck {
                    request_id: 16,
                    ok: false,
                    summary,
                } => {
                    assert!(summary.contains("đã xóa 1/2 tệp"), "{summary}");
                }
                other => panic!("Expected DeleteCollectedFiles partial ack, got {other:?}"),
            }

            // 17. Mở khóa USB.
            teacher.send(TeacherPacket::SetUsbLock {
                request_id: 17,
                locked: false,
            });
            assert!(matches!(
                teacher.read(),
                AgentPacket::UsbLockStatus { locked: false, .. }
            ));
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 17, ok: true, .. }
            ));

            drop(teacher);
        });

        let result = run_agent_session(
            &addr,
            TEST_SECRET,
            "MAY-01",
            "Nguyễn Minh Anh",
            "AA:BB:CC:DD:EE:01",
            &workdir,
            None,
        )
        .unwrap();

        server.join().unwrap();

        assert_eq!(result.commands_handled, 17);
        assert!(workdir.join("Desktop").join("Word.lnk").exists());
        assert!(
            !workdir.join("NopBai").join("bai_lam.py").exists(),
            "pha 2 kiểm tra phải xóa đúng tệp đã thu"
        );
        assert!(!workdir.join("Desktop").join("rac_game.txt").exists());
        assert!(workdir.join("Archive").join("rac_game.txt").exists());
        assert_eq!(
            fs::read(workdir.join("BaiTap").join("De_Thi.txt")).unwrap(),
            b"Cau 1: Lap trinh Rust"
        );

        let _ = fs::remove_dir_all(&workdir);
    }

    #[test]
    fn classroom_callbacks_and_new_teacher_packets_e2e() {
        let _session_guard = session_test_guard();
        // --- Callback điểm danh / StudentEvent qua writer (logic thuần) ---
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(8);
        let writer = Arc::new(SessionWriter {
            inner: Mutex::new(tx),
        });
        let shared = Arc::new(Mutex::new(SharedSessionState {
            active_app: "Desktop sạch".to_string(),
            window_title: String::new(),
            student_name: "Học sinh".to_string(),
            running_apps: vec![],
            stream_cfg: StreamConfig::default(),
        }));
        let submit = submit_checkin(&writer, &shared, &SharedRulesState::new());
        submit("Nguyễn Minh Anh".to_string(), "7A9".to_string()).unwrap();
        assert_eq!(
            AgentPacket::decode(&rx.recv().unwrap()).unwrap(),
            AgentPacket::StudentCheckIn {
                student_name: "Nguyễn Minh Anh".to_string(),
                class_name: "7A9".to_string(),
            }
        );
        assert_eq!(shared.lock().unwrap().student_name, "Nguyễn Minh Anh (7A9)");

        let send_event = event_sender(&writer);
        // Chat đang đóng (mặc định): tin nhắn bị agent từ chối, giơ tay được.
        classroom_ui::set_bubble(true, false, "07", false, event_sender(&writer), false)
            .unwrap();
        assert!(send_event(4, "Thầy ơi".to_string()).is_err());
        assert!(rx.try_recv().is_err(), "rejected message must not be sent");
        send_event(1, String::new()).unwrap();
        assert_eq!(
            AgentPacket::decode(&rx.recv().unwrap()).unwrap(),
            AgentPacket::StudentEvent { kind: 1, text: String::new() }
        );
        // Giáo viên mở chat: tin nhắn gửi được; đóng lại: khóa ngay.
        classroom_ui::set_bubble(true, false, "07", true, event_sender(&writer), false)
            .unwrap();
        send_event(4, "Thầy ơi, em chưa hiểu".to_string()).unwrap();
        assert!(matches!(
            AgentPacket::decode(&rx.recv().unwrap()).unwrap(),
            AgentPacket::StudentEvent { kind: 4, .. }
        ));
        classroom_ui::set_bubble(true, false, "07", false, event_sender(&writer), false)
            .unwrap();
        assert!(send_event(4, "nữa ạ".to_string()).is_err());
        classroom_ui::clear_session_callbacks(false);

        // --- Phiên thật với các gói mới ---
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let workdir = temp_session_dir("classroom_e2e");
        let teacher_workdir = workdir.clone();

        let server = thread::spawn(move || {
            let (conn, _) = listener.accept().unwrap();
            let mut teacher = StubTeacher::handshake(conn, true);
            assert!(matches!(teacher.read(), AgentPacket::Heartbeat { .. }));
            assert!(matches!(teacher.read(), AgentPacket::ScreenThumb { .. }));
            assert!(matches!(
                teacher.read(),
                AgentPacket::UsbLockStatus { locked: false, .. }
            ));

            let ack = |teacher: &mut StubTeacher, id: u64| match teacher.read() {
                AgentPacket::ActionAck { request_id, ok, summary } => {
                    assert_eq!(request_id, id);
                    (ok, summary)
                }
                other => panic!("Expected ActionAck #{id}, got {other:?}"),
            };

            // Điểm danh: mở, mở lại (refresh), hủy từ xa, hủy khi không mở.
            teacher.send(TeacherPacket::RequestCheckIn {
                request_id: 20,
                prompt: "Nhập họ tên và lớp".into(),
            });
            assert!(ack(&mut teacher, 20).0);
            teacher.send(TeacherPacket::RequestCheckIn {
                request_id: 21,
                prompt: "Nhập lại nhé".into(),
            });
            let (ok, summary) = ack(&mut teacher, 21);
            assert!(ok && summary.contains("đã mở sẵn"), "{summary}");
            teacher.send(TeacherPacket::CancelCheckIn { request_id: 22 });
            let (ok, summary) = ack(&mut teacher, 22);
            assert!(ok && summary.contains("Đã đóng"), "{summary}");
            teacher.send(TeacherPacket::CancelCheckIn { request_id: 23 });
            let (ok, summary) = ack(&mut teacher, 23);
            assert!(ok && summary.contains("Không có"), "{summary}");

            // Bong bóng số máy, chat đóng rồi mở rồi đóng; thông báo giáo viên.
            teacher.send(TeacherPacket::SetBubble {
                request_id: 24,
                enabled: true,
                locked: true,
                machine_number: "07".into(),
                chat_enabled: false,
            });
            let (ok, summary) = ack(&mut teacher, 24);
            assert!(ok && summary.contains("07") && summary.contains("chỉ giơ tay"), "{summary}");
            teacher.send(TeacherPacket::ShowMessage {
                request_id: 25,
                title: "Thầy thông báo".into(),
                text: "Cả lớp mở bài 3 nhé".into(),
            });
            assert!(ack(&mut teacher, 25).0);
            teacher.send(TeacherPacket::SetBubble {
                request_id: 26,
                enabled: true,
                locked: true,
                machine_number: "07".into(),
                chat_enabled: true,
            });
            let (ok, summary) = ack(&mut teacher, 26);
            assert!(ok && summary.contains("đã mở"), "{summary}");

            // RemoteInput: move không ack (ack tiếp theo phải là của down).
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 0, kind: 1, x: 500, y: 500, button: 0,
                wheel: 0, key_code: 0, modifiers: 0, text: String::new(),
            });
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 27, kind: 2, x: 500, y: 500, button: 0,
                wheel: 0, key_code: 0, modifiers: 0, text: String::new(),
            });
            assert!(ack(&mut teacher, 27).0);
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 28, kind: 3, x: 500, y: 500, button: 0,
                wheel: 0, key_code: 0, modifiers: 0, text: String::new(),
            });
            assert!(ack(&mut teacher, 28).0);
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 29, kind: 4, x: 500, y: 500, button: 0,
                wheel: -3, key_code: 0, modifiers: 0, text: String::new(),
            });
            assert!(ack(&mut teacher, 29).0);
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 30, kind: 5, x: 0, y: 0, button: 0,
                wheel: 0, key_code: 0x0D, modifiers: 0, text: String::new(),
            });
            assert!(ack(&mut teacher, 30).0);
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 31, kind: 7, x: 0, y: 0, button: 0,
                wheel: 0, key_code: 0, modifiers: 0, text: "Xin chào".into(),
            });
            assert!(ack(&mut teacher, 31).0);
            // key_code=0 không hợp lệ -> ack ok=false.
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 32, kind: 5, x: 0, y: 0, button: 0,
                wheel: 0, key_code: 0, modifiers: 0, text: String::new(),
            });
            assert!(!ack(&mut teacher, 32).0);

            // Thu bài khi NopBai trống: ack ok=false cảnh báo rõ.
            teacher.send(TeacherPacket::CollectFiles {
                request_id: 33,
                source_dir: "NopBai".into(),
                max_bytes: 1024 * 1024,
            });
            let (ok, summary) = ack(&mut teacher, 33);
            assert!(!ok && summary.contains("chưa đặt file vào Desktop\\NopBai"), "{summary}");
            assert!(teacher_workdir.join("NopBai").is_dir());
            assert!(teacher_workdir.join("BaiTap").is_dir());

            // Gửi bài vào BaiTap, chỉ lưu không mở: ack đường dẫn đầy đủ
            // và ghi rõ không mở.
            teacher.send(TeacherPacket::PushFile {
                request_id: 34,
                dest_subdir: "BaiTap".into(),
                filename: "De_Bai.txt".into(),
                data: b"Lam bai 3".to_vec(),
                open_mode: PUSH_OPEN_NONE,
                open_subdir: String::new(),
            });
            let (ok, summary) = ack(&mut teacher, 34);
            assert!(ok && summary.contains("BaiTap") && summary.contains("De_Bai.txt"), "{summary}");
            assert!(summary.contains("chỉ lưu, không mở"), "{summary}");
            assert_eq!(
                fs::read(teacher_workdir.join("BaiTap").join("De_Bai.txt")).unwrap(),
                b"Lam bai 3"
            );

            // Gửi cả thư mục: tệp lồng thư mục con giữ cấu trúc dưới
            // BaiTap/<gốc>/...; gói cuối mở thư mục gốc (execute_os_actions
            // tắt trong test nên không mở thật, nhưng đường dẫn/ack đúng).
            teacher.send(TeacherPacket::PushFile {
                request_id: 340,
                dest_subdir: "BaiTap/BaiTapTin7/HinhAnh".into(),
                filename: "Hinh1.txt".into(),
                data: b"hinh".to_vec(),
                open_mode: PUSH_OPEN_NONE,
                open_subdir: String::new(),
            });
            assert!(ack(&mut teacher, 340).0);
            teacher.send(TeacherPacket::PushFile {
                request_id: 341,
                dest_subdir: "BaiTap/BaiTapTin7".into(),
                filename: "De.txt".into(),
                data: b"de".to_vec(),
                open_mode: PUSH_OPEN_FOLDER,
                open_subdir: "BaiTap/BaiTapTin7".into(),
            });
            let (ok, summary) = ack(&mut teacher, 341);
            assert!(ok && summary.contains("BaiTapTin7"), "{summary}");
            assert_eq!(
                fs::read(
                    teacher_workdir
                        .join("BaiTap")
                        .join("BaiTapTin7")
                        .join("HinhAnh")
                        .join("Hinh1.txt")
                )
                .unwrap(),
                b"hinh"
            );

            // Traversal trong dest_subdir bị chặn, không ghi ra ngoài.
            teacher.send(TeacherPacket::PushFile {
                request_id: 342,
                dest_subdir: "BaiTap/../NopBai".into(),
                filename: "evil.txt".into(),
                data: b"evil".to_vec(),
                open_mode: PUSH_OPEN_NONE,
                open_subdir: String::new(),
            });
            assert!(!ack(&mut teacher, 342).0);
            assert!(!teacher_workdir.join("NopBai").join("evil.txt").exists());

            // Học sinh đặt file vào NopBai rồi thu lại: ok, số tệp/dung lượng/nguồn.
            fs::write(teacher_workdir.join("NopBai").join("bai_lam.txt"), b"bai lam").unwrap();
            teacher.send(TeacherPacket::CollectFiles {
                request_id: 35,
                source_dir: "NopBai".into(),
                max_bytes: 1024 * 1024,
            });
            assert!(matches!(
                teacher.read(),
                AgentPacket::FileCollected { request_id: 35, .. }
            ));
            let (ok, summary) = ack(&mut teacher, 35);
            assert!(ok && summary.contains("1 tệp") && summary.contains("7 bytes")
                && summary.contains("NopBai"), "{summary}");

            // Khóa màn hình: RemoteInput bị từ chối kèm lý do; move không ack.
            teacher.send(TeacherPacket::SetScreenLock {
                request_id: 36,
                locked: true,
                message: "Nghe giảng".into(),
            });
            assert!(matches!(teacher.read(), AgentPacket::Heartbeat { locked: true, .. }));
            assert!(matches!(teacher.read(), AgentPacket::ScreenThumb { .. }));
            assert!(ack(&mut teacher, 36).0);
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 0, kind: 1, x: 100, y: 100, button: 0,
                wheel: 0, key_code: 0, modifiers: 0, text: String::new(),
            });
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 37, kind: 2, x: 100, y: 100, button: 0,
                wheel: 0, key_code: 0, modifiers: 0, text: String::new(),
            });
            let (ok, summary) = ack(&mut teacher, 37);
            assert!(!ok && summary.contains("đang bị khóa"), "{summary}");
            teacher.send(TeacherPacket::SetScreenLock {
                request_id: 38,
                locked: false,
                message: String::new(),
            });
            assert!(matches!(teacher.read(), AgentPacket::Heartbeat { locked: false, .. }));
            assert!(matches!(teacher.read(), AgentPacket::ScreenThumb { .. }));
            assert!(ack(&mut teacher, 38).0);

            drop(teacher);
        });

        let result = run_agent_session(
            &addr,
            TEST_SECRET,
            "MAY-07",
            "Học Sinh Test",
            "AA:BB:CC:DD:EE:07",
            &workdir,
            None,
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(result.commands_handled, 24); // 22 ack (gồm 3 PushFile gửi thư mục/traversal) + 2 move không ack
        let _ = fs::remove_dir_all(&workdir);
    }

    #[test]
    fn browser_lock_reconcile_distinguishes_scopes_and_recovers_from_failures() {
        use std::cell::RefCell;

        // Unknown initial state + all off must rollback once: a lock left by
        // a previous session cannot survive unnoticed.
        let ops = RefCell::new(Vec::new());
        let (applied, msg) = reconcile_browser_lock_with_ops(
            None,
            false,
            false,
            false,
            |scope| {
                ops.borrow_mut().push(format!("apply:{scope:?}"));
                Ok("applied".into())
            },
            || {
                ops.borrow_mut().push("rollback".into());
                Ok("rolled back".into())
            },
        )
        .unwrap();
        assert_eq!(applied, Some(AppliedBrowserLock::default()));
        assert!(msg.contains("chưa rõ"), "{msg}");
        assert_eq!(ops.borrow().as_slice(), ["rollback"]);

        // Same effective scope: toggling the covered Cốc Cốc flag while
        // Internet lock is on performs no OS operation and does not re-kill
        // browsers.
        let ops = RefCell::new(Vec::new());
        let (applied, msg) = reconcile_browser_lock_with_ops(
            Some(AppliedBrowserLock {
                internet_lock: true,
                coccoc_lock: false,
            }),
            true,
            true,
            false,
            |scope| {
                ops.borrow_mut().push(format!("apply:{scope:?}"));
                Ok("applied".into())
            },
            || {
                ops.borrow_mut().push("rollback".into());
                Ok("rolled back".into())
            },
        )
        .unwrap();
        assert_eq!(
            applied,
            Some(AppliedBrowserLock {
                internet_lock: true,
                coccoc_lock: true
            })
        );
        assert!(msg.contains("không đóng lại trình duyệt"), "{msg}");
        assert!(ops.borrow().is_empty());

        // Cốc Cốc -> Internet upgrade failure re-applies Cốc Cốc-only.
        let ops = RefCell::new(Vec::new());
        let (applied, err) = reconcile_browser_lock_with_ops(
            Some(AppliedBrowserLock {
                internet_lock: false,
                coccoc_lock: true,
            }),
            true,
            true,
            false,
            |scope| {
                ops.borrow_mut().push(format!("apply:{scope:?}"));
                if scope == BrowserLockScope::Internet {
                    Err("netsh add Internet failed".into())
                } else {
                    Ok("coccoc restored".into())
                }
            },
            || Ok("rolled back".into()),
        )
        .unwrap_err();
        assert_eq!(
            applied,
            Some(AppliedBrowserLock {
                internet_lock: false,
                coccoc_lock: true
            })
        );
        assert!(err.contains("netsh add Internet failed"), "{err}");
        assert!(err.contains("coccoc restored"), "{err}");
        assert_eq!(ops.borrow().as_slice(), ["apply:Internet", "apply:CocCoc"]);

        // Internet -> Cốc Cốc: rollback, then Cốc Cốc apply failure restores
        // the previous Internet scope instead of leaving no lock.
        let ops = RefCell::new(Vec::new());
        let (applied, err) = reconcile_browser_lock_with_ops(
            Some(AppliedBrowserLock {
                internet_lock: true,
                coccoc_lock: true,
            }),
            false,
            true,
            false,
            |scope| {
                ops.borrow_mut().push(format!("apply:{scope:?}"));
                if scope == BrowserLockScope::CocCoc {
                    Err("reg add CocCoc failed".into())
                } else {
                    Ok("internet restored".into())
                }
            },
            || {
                ops.borrow_mut().push("rollback".into());
                Ok("rolled back".into())
            },
        )
        .unwrap_err();
        assert_eq!(
            applied,
            Some(AppliedBrowserLock {
                internet_lock: true,
                coccoc_lock: true
            })
        );
        assert!(err.contains("reg add CocCoc failed"), "{err}");
        assert!(err.contains("internet restored"), "{err}");
        assert_eq!(
            ops.borrow().as_slice(),
            ["rollback", "apply:CocCoc", "apply:Internet"]
        );

        // Rollback failure keeps the previous applied state for a later retry.
        let (applied, err) = reconcile_browser_lock_with_ops(
            Some(AppliedBrowserLock {
                internet_lock: true,
                coccoc_lock: true,
            }),
            false,
            false,
            false,
            |_| Ok("applied".into()),
            || Err("netsh delete failed".into()),
        )
        .unwrap_err();
        assert_eq!(
            applied,
            Some(AppliedBrowserLock {
                internet_lock: true,
                coccoc_lock: true
            })
        );
        assert!(err.contains("netsh delete failed"), "{err}");

        // Unknown initial state: rollback any previous (possibly wider)
        // lock first, then apply exactly the desired scope.
        let ops = RefCell::new(Vec::new());
        let (applied, msg) = reconcile_browser_lock_with_ops(
            None,
            false,
            true,
            false,
            |scope| {
                ops.borrow_mut().push(format!("apply:{scope:?}"));
                Ok("coccoc applied".into())
            },
            || {
                ops.borrow_mut().push("rollback".into());
                Ok("rolled back".into())
            },
        )
        .unwrap();
        assert_eq!(
            applied,
            Some(AppliedBrowserLock {
                internet_lock: false,
                coccoc_lock: true
            })
        );
        assert!(msg.contains("rollback trước"), "{msg}");
        assert_eq!(ops.borrow().as_slice(), ["rollback", "apply:CocCoc"]);

        // Unknown initial state + apply failure after rollback reports the
        // real error and the proven all-off applied state, never success.
        let (applied, err) = reconcile_browser_lock_with_ops(
            None,
            false,
            true,
            false,
            |_| Err("apply coccoc failed".into()),
            || Ok("cleanup rollback".into()),
        )
        .unwrap_err();
        assert_eq!(applied, Some(AppliedBrowserLock::default()));
        assert!(err.contains("apply coccoc failed"), "{err}");
        assert!(err.contains("cleanup rollback"), "{err}");
    }

    #[test]
    fn set_rules_ack_reports_each_rule_and_real_errors() {
        assert_eq!(
            ClassroomRules::default(),
            ClassroomRules {
                internet_lock: false,
                app_lock: true,
                sensitive_keywords: true,
                coccoc_lock: true,
            }
        );
        let (ok, summary) = set_rules_ack_summary(
            ClassroomRules::default(),
            Some(AppliedBrowserLock {
                internet_lock: false,
                coccoc_lock: true,
            }),
            "applied coccoc",
            true,
            true,
            true,
            false,
        );
        assert!(ok, "{summary}");
        for expected in [
            "[Dry-run] SetRules:",
            "internet_lock=tắt",
            "app_lock=bật",
            "app học tập chỉ cảnh báo",
            "sensitive_keywords=bật",
            "tiêu đề foreground",
            "coccoc_lock=bật",
            "riêng cho Cốc Cốc/browser.exe",
            "applied coccoc",
        ] {
            assert!(summary.contains(expected), "missing {expected}: {summary}");
        }

        let (ok, summary) = set_rules_ack_summary(
            ClassroomRules {
                internet_lock: true,
                app_lock: true,
                sensitive_keywords: false,
                coccoc_lock: false,
            },
            Some(AppliedBrowserLock::default()),
            "netsh.exe add rule failed: Access is denied",
            false,
            false,
            true,
            true,
        );
        assert!(!ok, "{summary}");
        for expected in [
            "internet_lock=bật theo yêu cầu nhưng CHƯA áp dụng được",
            // Legacy always_on_safeguard=false no longer disables the
            // default lock while the scanner really is running.
            "app_lock=bật (background scanner",
            "sensitive_keywords=tắt",
            "coccoc_lock=tắt",
            "lỗi trình duyệt: netsh.exe add rule failed: Access is denied",
        ] {
            assert!(summary.contains(expected), "missing {expected}: {summary}");
        }

        // Scanner not actually running in real OS mode: honest failure.
        let (ok, summary) = set_rules_ack_summary(
            ClassroomRules::default(),
            Some(AppliedBrowserLock {
                internet_lock: false,
                coccoc_lock: true,
            }),
            "applied coccoc",
            true,
            true,
            false,
            true,
        );
        assert!(!ok, "{summary}");
        assert!(summary.contains("app_lock=bật theo yêu cầu nhưng CHƯA thực thi"), "{summary}");
        assert!(
            summary.contains("sensitive_keywords=bật theo yêu cầu nhưng CHƯA thực thi"),
            "{summary}"
        );
    }

    #[test]
    fn default_locks_apply_without_teacher_packet_and_toggle_via_desired_state() {
        // Fresh process state: default locks ON, nothing applied yet,
        // SafeGuard toggles ON — no teacher packet involved.
        let state = SharedRulesState::new();
        assert_eq!(state.desired_rules(), ClassroomRules::default());
        assert_eq!(
            state.desired_rules().safeguard_toggles(),
            SafeGuardRuleToggles::default()
        );
        assert_eq!(state.applied_browser_lock(), None);
        assert!(!state.safeguard_running());

        // Automatic default application (startup/connect, dry-run here):
        // Cốc Cốc policy/firewall apply, open browser is not killed.
        let (ok, detail) =
            state.reconcile_desired_browser_lock("192.168.1.0/24", false, false);
        assert!(ok, "{detail}");
        assert!(detail.contains("không trình duyệt nào"), "{detail}");
        assert_eq!(
            state.applied_browser_lock(),
            Some(AppliedBrowserLock {
                internet_lock: false,
                coccoc_lock: true
            })
        );

        // Reconnect with same subnet/scope: no re-apply, no re-kill.
        let (ok, detail) =
            state.reconcile_desired_browser_lock("192.168.1.0/24", false, false);
        assert!(ok && detail.contains("Giữ nguyên"), "{detail}");

        // Teacher subnet changed: firewall complement rebuilt, still no kill.
        let (ok, detail) =
            state.reconcile_desired_browser_lock("10.0.5.0/24", false, false);
        assert!(ok && detail.contains("Subnet máy giáo viên đã đổi"), "{detail}");
        assert!(detail.contains("không trình duyệt nào"), "{detail}");

        // Teacher turns everything off via SetRules desired state: real
        // rollback of both scopes.
        state.set_desired_rules(ClassroomRules {
            internet_lock: false,
            app_lock: false,
            sensitive_keywords: false,
            coccoc_lock: false,
        });
        let (ok, detail) =
            state.reconcile_desired_browser_lock("10.0.5.0/24", false, true);
        assert!(ok && detail.contains("Sẵn sàng gỡ"), "{detail}");
        assert_eq!(
            state.applied_browser_lock(),
            Some(AppliedBrowserLock::default())
        );

        // Teacher turns the defaults back on: applies immediately and the
        // explicit transition closes browser.exe.
        state.set_desired_rules(ClassroomRules::default());
        let (ok, detail) =
            state.reconcile_desired_browser_lock("10.0.5.0/24", false, true);
        assert!(ok, "{detail}");
        assert!(detail.contains("đóng browser.exe"), "{detail}");
        assert_eq!(
            state.applied_browser_lock(),
            Some(AppliedBrowserLock {
                internet_lock: false,
                coccoc_lock: true
            })
        );

        // Violations queued while offline drain exactly once.
        state.queue_violation(QueuedViolation {
            category_code: 3,
            matched_rule: "robloxplayerbeta.exe".into(),
            detail: "offline finding".into(),
            auto_locked: false,
        });
        assert_eq!(state.drain_queued_violations().len(), 1);
        assert!(state.drain_queued_violations().is_empty());
    }

    #[test]
    fn set_rules_session_e2e_transitions_and_legacy_preserves_coccoc() {
        let _session_guard = session_test_guard();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let workdir = temp_session_dir("set_rules_e2e");

        let server = thread::spawn(move || {
            let (conn, _) = listener.accept().unwrap();
            let mut teacher = StubTeacher::handshake(conn, true);
            assert!(matches!(teacher.read(), AgentPacket::Heartbeat { .. }));
            assert!(matches!(teacher.read(), AgentPacket::ScreenThumb { .. }));
            assert!(matches!(
                teacher.read(),
                AgentPacket::UsbLockStatus { locked: false, .. }
            ));

            let ack = |teacher: &mut StubTeacher, id: u64| match teacher.read() {
                AgentPacket::ActionAck {
                    request_id,
                    ok,
                    summary,
                } => {
                    assert_eq!(request_id, id);
                    (ok, summary)
                }
                other => panic!("Expected ActionAck #{id}, got {other:?}"),
            };
            let rules = |request_id, internet_lock, app_lock, sensitive_keywords, coccoc_lock| {
                TeacherPacket::SetRules {
                    request_id,
                    internet_lock,
                    app_lock,
                    sensitive_keywords,
                    coccoc_lock,
                }
            };

            // Default Cốc Cốc lock was already applied on connect, before
            // any teacher packet; the first SetRules only confirms it.
            teacher.send(rules(40, false, true, true, true));
            let (ok, summary) = ack(&mut teacher, 40);
            assert!(ok, "{summary}");
            assert!(summary.contains("internet_lock=tắt"), "{summary}");
            assert!(summary.contains("app_lock=bật"), "{summary}");
            assert!(summary.contains("sensitive_keywords=bật"), "{summary}");
            assert!(summary.contains("coccoc_lock=bật"), "{summary}");
            assert!(summary.contains("browser.exe"), "{summary}");
            assert!(summary.contains("Giữ nguyên"), "{summary}");
            assert!(summary.contains("[Dry-run]"), "{summary}");

            // Same rules again: no re-apply / no browser re-kill.
            teacher.send(rules(41, false, true, true, true));
            let (ok, summary) = ack(&mut teacher, 41);
            assert!(ok && summary.contains("Giữ nguyên"), "{summary}");
            assert!(summary.contains("không đóng lại trình duyệt"), "{summary}");

            // Upgrade to Internet while turning SafeGuard toggles off.
            teacher.send(rules(42, true, false, false, true));
            let (ok, summary) = ack(&mut teacher, 42);
            assert!(ok, "{summary}");
            assert!(summary.contains("internet_lock=bật (đã áp dụng"), "{summary}");
            assert!(summary.contains("app_lock=tắt"), "{summary}");
            assert!(summary.contains("sensitive_keywords=tắt"), "{summary}");
            assert!(summary.contains("nằm trong khóa Internet"), "{summary}");

            // Internet off + Cốc Cốc on downgrades instead of full unlock.
            teacher.send(rules(43, false, true, false, true));
            let (ok, summary) = ack(&mut teacher, 43);
            assert!(ok, "{summary}");
            assert!(
                summary.contains("Đã gỡ khóa Internet cứng nhưng giữ khóa Cốc Cốc riêng"),
                "{summary}"
            );
            assert!(summary.contains("app_lock=bật"), "{summary}");
            assert!(summary.contains("sensitive_keywords=tắt"), "{summary}");

            // Both browser locks off: full rollback.
            teacher.send(rules(44, false, true, true, false));
            let (ok, summary) = ack(&mut teacher, 44);
            assert!(ok, "{summary}");
            assert!(summary.contains("coccoc_lock=tắt"), "{summary}");
            assert!(summary.contains("Sẵn sàng gỡ"), "{summary}");

            // Legacy hard lock on, then SetRules adds Cốc Cốc under it.
            teacher.send(TeacherPacket::SetHardInternetLock {
                request_id: 45,
                enabled: true,
                teacher_lan_subnet: "AUTO".into(),
            });
            let (ok, summary) = ack(&mut teacher, 45);
            assert!(ok, "{summary}");
            assert!(summary.contains("coccoc_lock đã áp dụng=tắt"), "{summary}");

            teacher.send(rules(46, true, true, true, true));
            let (ok, summary) = ack(&mut teacher, 46);
            assert!(ok && summary.contains("Giữ nguyên"), "{summary}");
            assert!(summary.contains("nằm trong khóa Internet"), "{summary}");

            // Legacy Internet off must preserve applied Cốc Cốc lock.
            teacher.send(TeacherPacket::SetHardInternetLock {
                request_id: 47,
                enabled: false,
                teacher_lan_subnet: "AUTO".into(),
            });
            let (ok, summary) = ack(&mut teacher, 47);
            assert!(ok, "{summary}");
            assert!(
                summary.contains("giữ khóa Cốc Cốc riêng"),
                "{summary}"
            );
            assert!(summary.contains("coccoc_lock đã áp dụng=bật"), "{summary}");

            // Final all-off rollback.
            teacher.send(rules(48, false, false, false, false));
            let (ok, summary) = ack(&mut teacher, 48);
            assert!(ok, "{summary}");
            assert!(summary.contains("internet_lock=tắt"), "{summary}");
            assert!(summary.contains("app_lock=tắt"), "{summary}");
            assert!(summary.contains("sensitive_keywords=tắt"), "{summary}");
            assert!(summary.contains("coccoc_lock=tắt"), "{summary}");
            assert!(summary.contains("Sẵn sàng gỡ"), "{summary}");

            drop(teacher);
        });

        let result = run_agent_session(
            &addr,
            TEST_SECRET,
            "MAY-08",
            "Học Sinh Test",
            "AA:BB:CC:DD:EE:08",
            &workdir,
            None,
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(result.commands_handled, 9);
        // The connect-time default application is in the session log and
        // did not kill an already-open browser.
        let log = result.log_lines.join("\n");
        assert!(log.contains("Khóa mặc định khi kết nối"), "{log}");
        assert!(log.contains("coccoc_lock=bật"), "{log}");
        assert!(log.contains("không trình duyệt nào"), "{log}");
        let _ = fs::remove_dir_all(&workdir);
    }

    #[test]
    fn writer_queue_full_is_classified_not_fatal() {
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(1);
        let writer = SessionWriter {
            inner: Mutex::new(tx),
        };
        let packet = AgentPacket::Heartbeat {
            active_app: "Desktop".into(),
            window_title: "Desktop".into(),
            cpu_pct: 1,
            ram_pct: 1,
            locked: false,
            running_apps: vec![],
        };
        assert!(writer.write_packet_classified(&packet).is_ok());
        // Hàng đợi đầy: Full (bỏ nhịp), không phải mất phiên.
        assert_eq!(
            writer.write_packet_classified(&packet),
            Err(WriteQueueError::Full)
        );
        drop(rx);
        assert!(matches!(
            writer.write_packet_classified(&packet),
            Err(WriteQueueError::Closed(_))
        ));
    }

    #[test]
    fn resolve_student_folder_canonicalizes_baitap_case() {
        let base = std::env::temp_dir().join("qlpm_case_test");
        let paths = StudentPaths {
            desktop: base.join("Desktop"),
            baitap: base.join("Desktop").join("BaiTap"),
            nopbai: base.join("Desktop").join("NopBai"),
            archive: base.join("Archive"),
            is_override: false,
        };
        assert_eq!(
            resolve_student_folder(&paths, "baitap/BaiTapTin7").unwrap(),
            paths.baitap.join("BaiTapTin7")
        );
        assert_eq!(
            resolve_student_folder(&paths, "NOPBAI").unwrap(),
            paths.nopbai
        );
        assert!(resolve_student_folder(&paths, "baitap/../NopBai").is_err());
    }

    #[test]
    fn shared_process_sampler_reuses_fresh_snapshot() {
        let sampler = SharedProcessSampler::new();
        let mut calls = 0usize;
        let s1 = sampler.latest_or_sample(Duration::from_secs(3), || {
            calls += 1;
            (Some((42, "word.exe".into(), "Bai tap".into())), vec!["word.exe".into()])
        });
        assert_eq!(calls, 1);
        assert_eq!(s1.seq, 1);
        assert_eq!(s1.active_app, "word.exe");

        // Fresh read must not invoke producer again
        let s2 = sampler.latest_or_sample(Duration::from_secs(3), || {
            calls += 1;
            (Some((99, "game.exe".into(), "Game".into())), vec!["game.exe".into()])
        });
        assert_eq!(calls, 1);
        assert_eq!(s2.seq, 1);
        assert_eq!(s2.foreground_pid, Some(42));
        assert_eq!(sampler.latest_seq(), 1);

        // Zero max_age forces refresh once
        let s3 = sampler.latest_or_sample(Duration::ZERO, || {
            calls += 1;
            (Some((7, "excel.exe".into(), "Bang tinh".into())), vec!["excel.exe".into()])
        });
        assert_eq!(calls, 2);
        assert_eq!(s3.seq, 2);
        assert_eq!(s3.active_app, "excel.exe");
    }

    #[test]
    fn set_stream_mode_accepts_100ms_interval() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let teacher_thread = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let server_nonce = "server-nonce-100ms".to_string();
            TeacherPacket::Challenge {
                server_nonce: server_nonce.clone(),
            }
            .write_to(&mut stream)
            .unwrap();
            let hello = match AgentPacket::read_from(&mut stream).unwrap() {
                AgentPacket::Hello { agent_nonce, .. } => agent_nonce,
                other => panic!("expected Hello, got {other:?}"),
            };
            TeacherPacket::Welcome {
                accepted: true,
                message: "ok".into(),
                thumb_interval_ms: 2500,
                server_nonce: server_nonce.clone(),
                proof: teacher_proof(TEST_SECRET, &hello, &server_nonce, "MAY01"),
            }
            .write_to(&mut stream)
            .unwrap();
            let mut session = SecureSession::new(TEST_SECRET, &hello, &server_nonce, true);

            let pkt = TeacherPacket::SetStreamMode {
                request_id: 55,
                hd: true,
                width: 640,
                height: 360,
                interval_ms: 100,
                quality: 65,
            };
            let frame = session.seal(&pkt.encode());
            write_frame(&mut stream, &frame).unwrap();

            loop {
                let raw = read_frame(&mut stream).unwrap();
                let opened = session.open(&raw).unwrap();
                if let AgentPacket::ActionAck { request_id: 55, ok, summary } =
                    AgentPacket::decode(&opened).unwrap()
                {
                    return (ok, summary);
                }
            }
        });

        let opts = AgentSessionOptions {
            execute_os_actions: false,
            enable_background_loop: false,
            ..AgentSessionOptions::default()
        };
        let _res = run_agent_session_with_options(
            &addr.to_string(),
            TEST_SECRET,
            "MAY01",
            "HS 1",
            "AA:BB:CC:DD:EE:01",
            &opts,
            None,
        );
        let (ok, summary) = teacher_thread.join().unwrap();
        assert!(ok, "{summary}");
        assert!(summary.contains("100ms"), "expected 100ms in summary, got: {summary}");
    }


    #[test]
    fn broadcast_audio_packets_e2e_no_chunk_ack_and_broadcast_stop_stops_audio() {
        let _session_guard = session_test_guard();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let workdir = temp_session_dir("broadcast_audio_e2e");

        let server = thread::spawn(move || {
            let (conn, _) = listener.accept().unwrap();
            let mut teacher = StubTeacher::handshake(conn, true);
            assert!(matches!(teacher.read(), AgentPacket::Heartbeat { .. }));
            assert!(matches!(teacher.read(), AgentPacket::ScreenThumb { .. }));
            assert!(matches!(
                teacher.read(),
                AgentPacket::UsbLockStatus { locked: false, .. }
            ));

            let expect_ack = |teacher: &mut StubTeacher, id: u64| match teacher.read() {
                AgentPacket::ActionAck {
                    request_id,
                    ok,
                    summary,
                } => {
                    assert_eq!(request_id, id, "ack không đúng thứ tự: {summary}");
                    assert!(ok, "ack #{id} phải ok: {summary}");
                    summary
                }
                other => panic!("Expected ActionAck #{id}, got {other:?}"),
            };

            teacher.send(TeacherPacket::BroadcastStart {
                request_id: 60,
                mode: qlpm_common::wire::BROADCAST_MODE_WINDOW,
                label: "Bài giảng Tin 8".to_string(),
                fps: 10,
            });
            expect_ack(&mut teacher, 60);

            teacher.send(TeacherPacket::BroadcastAudioStart {
                request_id: 61,
                sample_rate: qlpm_common::wire::BROADCAST_AUDIO_SAMPLE_RATE,
                channels: 1,
            });
            let summary = expect_ack(&mut teacher, 61);
            assert!(summary.contains("22050"), "{summary}");

            // Chunk âm thanh + khung hình: không ack nào được sinh ra,
            // ack tiếp theo phải là của BroadcastAudioStop.
            for seq in 1..=3u64 {
                teacher.send(TeacherPacket::BroadcastAudio {
                    seq,
                    timestamp_ms: seq * 100,
                    pcm_bytes: vec![0u8; 4_410],
                });
            }
            teacher.send(TeacherPacket::BroadcastAudioStop { request_id: 62 });
            expect_ack(&mut teacher, 62);

            // Bật tiếng lại rồi dừng chiếu hình: BroadcastStop phải
            // dừng cả âm thanh dù không có BroadcastAudioStop riêng.
            teacher.send(TeacherPacket::BroadcastAudioStart {
                request_id: 63,
                sample_rate: qlpm_common::wire::BROADCAST_AUDIO_SAMPLE_RATE,
                channels: 1,
            });
            expect_ack(&mut teacher, 63);
            teacher.send(TeacherPacket::BroadcastAudio {
                seq: 1,
                timestamp_ms: 0,
                pcm_bytes: vec![0u8; 4_410],
            });
            teacher.send(TeacherPacket::BroadcastStop { request_id: 64 });
            let summary = expect_ack(&mut teacher, 64);
            assert!(summary.contains("âm thanh"), "{summary}");

            drop(teacher);
        });

        let result = run_agent_session(
            &addr,
            TEST_SECRET,
            "MAY-02",
            "Học Sinh Test",
            "AA:BB:CC:DD:EE:02",
            &workdir,
            None,
        )
        .unwrap();
        server.join().unwrap();

        // BroadcastStart/AudioStart/AudioStop/AudioStart/BroadcastStop;
        // chunk âm thanh không tính là lệnh có ack.
        assert_eq!(result.commands_handled, 5);
        assert!(
            !crate::broadcast_audio::shared_player().snapshot().active,
            "âm thanh phải dừng sau BroadcastStop/mất kết nối"
        );
        let _ = fs::remove_dir_all(&workdir);
    }
