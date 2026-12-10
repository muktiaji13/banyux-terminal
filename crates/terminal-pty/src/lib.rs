pub mod ipc;
pub mod pty;
pub mod shell;

pub use ipc::{send_ipc_request, IpcRequest, IpcResponse, IpcServer, IpcTabInfo, PendingIpcCall};
pub use pty::{ExitInfo, PtyEvent, PtySession};
pub use shell::{
    expand_tilde, find_in_path, is_executable_file, resolve_user_shell, resolve_working_directory,
    SpawnSpec,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use terminal_core::TerminalEmulator;

    fn collect_until_exit_or_marker(
        pty: &PtySession,
        term: &mut TerminalEmulator,
        marker: Option<&str>,
        timeout: Duration,
    ) -> Option<ExitInfo> {
        let deadline = Instant::now() + timeout;
        let mut exit_info = None;
        while Instant::now() < deadline {
            if let Some(ev) = pty.recv_event_timeout(Duration::from_millis(40)) {
                match ev {
                    PtyEvent::Output(bytes) => {
                        term.feed_bytes(&bytes);
                        for reply in term.screen.take_pending_replies() {
                            let _ = pty.write_input(&reply);
                        }
                        if let Some(m) = marker {
                            if term.screen.screen_text().contains(m) {
                                return exit_info;
                            }
                        }
                    }
                    PtyEvent::Exited(info) => {
                        exit_info = Some(info);
                        break;
                    }
                }
            }
        }
        exit_info
    }

    #[test]
    fn pty_spawns_bash_roundtrips_io_resize_and_exits_cleanly() {
        let mut spec = SpawnSpec {
            program: "/bin/bash".into(),
            args: vec!["--noprofile".into(), "--norc".into()],
            cols: 80,
            rows: 24,
            ..SpawnSpec::default()
        };
        let dir = tempfile::tempdir();
        assert!(dir.is_ok());
        let tmp = match dir {
            Ok(t) => t,
            Err(_) => return,
        };
        spec.cwd = tmp.path().to_path_buf();

        let pty_res = PtySession::spawn(&spec, None);
        assert!(pty_res.is_ok());
        let pty = match pty_res {
            Ok(p) => p,
            Err(_) => return,
        };
        let mut term = TerminalEmulator::new(80, 24, 1000);

        assert!(pty
            .write_input(b"pwd; printf 'READY_%s\\n' MARKER_1\r")
            .is_ok());
        collect_until_exit_or_marker(
            &pty,
            &mut term,
            Some("READY_MARKER_1"),
            Duration::from_secs(4),
        );
        let screen_txt = term.screen.screen_text();
        assert!(screen_txt.contains("READY_MARKER_1"));
        assert!(screen_txt.contains(&tmp.path().to_string_lossy().into_owned()));

        // Verify TIOCSWINSZ resize updates kernel TTY dimensions inside the child shell!
        assert!(pty.resize(132, 43, 1056, 774).is_ok());
        term.resize(132, 43);
        assert!(pty
            .write_input(b"stty size; printf 'SIZE_%s\\n' DONE\r")
            .is_ok());
        collect_until_exit_or_marker(&pty, &mut term, Some("SIZE_DONE"), Duration::from_secs(4));
        assert!(term.screen.screen_text().contains("43 132"));

        // Verify clean EOF exit and PID reaping (zero zombies).
        let pid = pty.child_pid();
        assert!(pty.write_input(b"exit 0\r").is_ok());
        let exit_info = collect_until_exit_or_marker(&pty, &mut term, None, Duration::from_secs(4));
        assert_eq!(
            exit_info,
            Some(ExitInfo {
                code: Some(0),
                signal: None
            })
        );
        assert!(pty.is_exited());
        let kill_probe = unsafe { libc::kill(pid, 0) };
        assert_eq!(kill_probe, -1);
    }

    #[test]
    fn pty_ctrl_c_delivers_sigint_to_foreground_job() {
        let spec = SpawnSpec {
            program: "/bin/bash".into(),
            args: vec!["--noprofile".into(), "--norc".into(), "-i".into()],
            cols: 80,
            rows: 24,
            ..SpawnSpec::default()
        };
        let Ok(pty) = PtySession::spawn(&spec, None) else {
            panic!("failed to spawn interactive bash");
        };
        let mut term = TerminalEmulator::new(80, 24, 500);

        assert!(pty.write_input(b"printf 'SHELL_%s\\n' READY\r").is_ok());
        collect_until_exit_or_marker(&pty, &mut term, Some("SHELL_READY"), Duration::from_secs(4));

        // Start a foreground sleep and verify has_active_foreground_process() turns true, then interrupt with Ctrl+C (0x03).
        assert!(pty.write_input(b"sleep 30\r").is_ok());
        let wait_fg = Instant::now() + Duration::from_secs(2);
        while Instant::now() < wait_fg && !pty.has_active_foreground_process() {
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(pty.has_active_foreground_process());

        // Send Ctrl+C (0x03) -> SIGINT interrupts sleep 30 while keeping interactive bash alive!
        assert!(pty.write_input(&[0x03]).is_ok());
        assert!(pty.write_input(b"printf 'AFTER_%s\\n' SIGINT\r").is_ok());
        collect_until_exit_or_marker(
            &pty,
            &mut term,
            Some("AFTER_SIGINT"),
            Duration::from_secs(4),
        );
        assert!(term.screen.screen_text().contains("AFTER_SIGINT"));
        assert!(pty.write_input(b"exit\r").is_ok());
        let _ = collect_until_exit_or_marker(&pty, &mut term, None, Duration::from_secs(3));
    }

    #[test]
    fn pty_large_output_flood_stays_bounded_and_responsive() {
        let spec = SpawnSpec {
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                "i=0; while [ $i -lt 25000 ]; do printf 'flood-line-%05d-banyux-terminal\\n' $i; i=$((i+1)); done; echo FLOOD_COMPLETE".into(),
            ],
            cols: 80,
            rows: 24,
            ..SpawnSpec::default()
        };
        let Ok(pty) = PtySession::spawn(&spec, None) else {
            panic!("failed to spawn flood command");
        };
        let mut term = TerminalEmulator::new(80, 24, 2_000);
        let exit = collect_until_exit_or_marker(&pty, &mut term, None, Duration::from_secs(8));
        assert_eq!(
            exit,
            Some(ExitInfo {
                code: Some(0),
                signal: None
            })
        );
        assert!(term.screen.screen_text().contains("FLOOD_COMPLETE"));
        assert_eq!(term.screen.scrollback.len(), 2_000);
    }

    #[test]
    fn authenticated_unix_socket_ipc_roundtrip() {
        let Ok(tmp) = tempfile::tempdir() else {
            panic!("tempdir failed");
        };
        let sock_path = tmp.path().join("control.sock");
        let Ok(server) = IpcServer::bind(sock_path.clone(), None) else {
            panic!("ipc server bind failed");
        };

        let ping = send_ipc_request(&sock_path, &IpcRequest::Ping);
        assert_eq!(ping, Ok(IpcResponse::success("pong")));

        let client_sock = sock_path.clone();
        let client =
            std::thread::spawn(move || send_ipc_request(&client_sock, &IpcRequest::ListTabs));

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut handled = false;
        while Instant::now() < deadline {
            if let Some(call) = server.try_recv() {
                assert_eq!(call.request, IpcRequest::ListTabs);
                let _ = call.reply_tx.send(IpcResponse {
                    ok: true,
                    message: "1 tab".into(),
                    tabs: Some(vec![IpcTabInfo {
                        index: 0,
                        title: "bash".into(),
                        active: true,
                        pane_count: 1,
                        cwd: Some("/home/mukti".into()),
                    }]),
                });
                handled = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(handled);
        let resp = client.join().ok().and_then(Result::ok);
        assert!(resp.is_some_and(|r| r.ok && r.tabs.unwrap_or_default().len() == 1));
    }
}
