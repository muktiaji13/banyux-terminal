use std::path::Path;
use std::time::{Duration, Instant};

use terminal_core::TerminalEmulator;
use terminal_pty::{is_executable_file, ExitInfo, PtyEvent, PtySession, SpawnSpec};

fn pump_until<F>(
    pty: &PtySession,
    term: &mut TerminalEmulator,
    timeout: Duration,
    mut predicate: F,
) -> bool
where
    F: FnMut(&TerminalEmulator, Option<ExitInfo>) -> bool,
{
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(ev) = pty.recv_event_timeout(Duration::from_millis(35)) {
            match ev {
                PtyEvent::Output(bytes) => {
                    term.feed_bytes(&bytes);
                    for reply in term.screen.take_pending_replies() {
                        let _ = pty.write_input(&reply);
                    }
                    if predicate(term, None) {
                        return true;
                    }
                }
                PtyEvent::Exited(info) => {
                    return predicate(term, Some(info));
                }
            }
        }
    }
    false
}

#[test]
fn compat_bash_and_zsh_shells_and_color_cli_tools() {
    // 1. Bash + ls --color=always + grep --color=always
    let spec = SpawnSpec {
        program: "/usr/bin/bash".into(),
        args: vec!["--noprofile".into(), "--norc".into()],
        cols: 100,
        rows: 28,
        ..SpawnSpec::default()
    };
    let Ok(pty) = PtySession::spawn(&spec, None) else {
        panic!("bash spawn failed");
    };
    let mut term = TerminalEmulator::new(100, 28, 1000);
    assert!(pty
        .write_input(b"ls --color=always /; printf 'BASH_%s\\n' OK; exit 0\r")
        .is_ok());
    let ok = pump_until(&pty, &mut term, Duration::from_secs(5), |t, exit| {
        exit.is_some() && t.screen.screen_text().contains("BASH_OK")
    });
    assert!(ok, "Bash CLI color compatibility failed");

    // 2. Zsh if installed on host
    if is_executable_file(Path::new("/usr/bin/zsh")) {
        let zspec = SpawnSpec {
            program: "/usr/bin/zsh".into(),
            args: vec!["-f".into()],
            cols: 100,
            rows: 28,
            ..SpawnSpec::default()
        };
        let Ok(zpty) = PtySession::spawn(&zspec, None) else {
            panic!("zsh spawn failed");
        };
        let mut zterm = TerminalEmulator::new(100, 28, 1000);
        assert!(zpty
            .write_input(b"printf 'ZSH_%s\\n' READY; exit 0\r")
            .is_ok());
        let zok = pump_until(&zpty, &mut zterm, Duration::from_secs(5), |t, exit| {
            exit.is_some() && t.screen.screen_text().contains("ZSH_READY")
        });
        assert!(zok, "Zsh interactive compatibility failed");
    }
}

#[test]
fn compat_python3_and_nodejs_repls_and_ssh_client() {
    if is_executable_file(Path::new("/usr/bin/python3")) {
        let pspec = SpawnSpec {
            program: "/usr/bin/python3".into(),
            args: vec!["-i".into(), "-q".into()],
            cols: 80,
            rows: 24,
            ..SpawnSpec::default()
        };
        let Ok(ppty) = PtySession::spawn(&pspec, None) else {
            panic!("python3 spawn failed");
        };
        let mut pterm = TerminalEmulator::new(80, 24, 500);
        assert!(ppty
            .write_input(b"print('PY_RES_' + str(21 * 2))\rquit()\r")
            .is_ok());
        let pok = pump_until(&ppty, &mut pterm, Duration::from_secs(6), |t, exit| {
            exit.is_some() && t.screen.screen_text().contains("PY_RES_42")
        });
        assert!(pok, "Python3 REPL compatibility failed");
    }

    if is_executable_file(Path::new("/usr/bin/node")) {
        let nspec = SpawnSpec {
            program: "/usr/bin/node".into(),
            args: vec!["-i".into()],
            cols: 80,
            rows: 24,
            ..SpawnSpec::default()
        };
        let Ok(npty) = PtySession::spawn(&nspec, None) else {
            panic!("node spawn failed");
        };
        let mut nterm = TerminalEmulator::new(80, 24, 500);
        assert!(npty
            .write_input(b"console.log('NODE_RES_' + (19 + 23))\r.exit\r")
            .is_ok());
        let nok = pump_until(&npty, &mut nterm, Duration::from_secs(8), |t, exit| {
            exit.is_some() && t.screen.screen_text().contains("NODE_RES_42")
        });
        assert!(nok, "Node.js REPL compatibility failed");
    }

    if is_executable_file(Path::new("/usr/bin/ssh")) {
        let sspec = SpawnSpec {
            program: "/usr/bin/ssh".into(),
            args: vec!["-V".into()],
            cols: 80,
            rows: 24,
            ..SpawnSpec::default()
        };
        let Ok(spty) = PtySession::spawn(&sspec, None) else {
            panic!("ssh spawn failed");
        };
        let mut sterm = TerminalEmulator::new(80, 24, 200);
        let sok = pump_until(&spty, &mut sterm, Duration::from_secs(4), |t, exit| {
            exit.is_some() && t.screen.screen_text().contains("OpenSSH")
        });
        assert!(sok, "OpenSSH PTY output failed");
    }
}

#[test]
fn compat_fullscreen_tui_apps_nvim_nano_htop_and_tmux() {
    let Ok(tmp) = tempfile::tempdir() else {
        panic!("tempdir failed");
    };
    let sample_file = tmp.path().join("sample.txt");
    assert!(std::fs::write(&sample_file, "BANYUX_TUI_BUFFER_CONTENT\n").is_ok());

    // 1. Neovim (nvim --clean): enters alternate screen, renders buffer, exits cleanly on :q!
    if is_executable_file(Path::new("/usr/bin/nvim")) {
        let vspec = SpawnSpec {
            program: "/usr/bin/nvim".into(),
            args: vec!["--clean".into(), sample_file.to_string_lossy().into_owned()],
            cols: 90,
            rows: 26,
            ..SpawnSpec::default()
        };
        let Ok(vpty) = PtySession::spawn(&vspec, None) else {
            panic!("nvim spawn failed");
        };
        let mut vterm = TerminalEmulator::new(90, 26, 500);
        let rendered = pump_until(&vpty, &mut vterm, Duration::from_secs(6), |t, _| {
            t.screen.in_alt_screen() && t.screen.screen_text().contains("BANYUX_TUI_BUFFER_CONTENT")
        });
        assert!(rendered, "Neovim did not render buffer in alternate screen");
        assert!(vpty.write_input(b"\x1b:q!\r").is_ok());
        let exited = pump_until(&vpty, &mut vterm, Duration::from_secs(5), |t, exit| {
            exit.is_some() && !t.screen.in_alt_screen()
        });
        assert!(
            exited,
            "Neovim did not restore primary screen and exit cleanly"
        );
    }

    // 2. GNU Nano: enters alternate screen, displays file text, exits on Ctrl+X (0x18)
    if is_executable_file(Path::new("/usr/bin/nano")) {
        let nspec = SpawnSpec {
            program: "/usr/bin/nano".into(),
            args: vec![
                "--ignorercfiles".into(),
                sample_file.to_string_lossy().into_owned(),
            ],
            cols: 90,
            rows: 26,
            ..SpawnSpec::default()
        };
        let Ok(npty) = PtySession::spawn(&nspec, None) else {
            panic!("nano spawn failed");
        };
        let mut nterm = TerminalEmulator::new(90, 26, 500);
        let rendered = pump_until(&npty, &mut nterm, Duration::from_secs(5), |t, _| {
            t.screen.in_alt_screen() && t.screen.screen_text().contains("BANYUX_TUI_BUFFER_CONTENT")
        });
        assert!(rendered, "Nano did not render file in alternate screen");
        assert!(npty.write_input(&[0x18]).is_ok());
        let exited = pump_until(&npty, &mut nterm, Duration::from_secs(4), |_, exit| {
            exit.is_some()
        });
        assert!(exited, "Nano did not exit on Ctrl+X");
    }

    // 3. Htop: enters alternate screen, renders CPU/Mem meters, quits on 'q' (or F10)
    if is_executable_file(Path::new("/usr/bin/htop")) {
        let mut hspec = SpawnSpec {
            program: "/usr/bin/htop".into(),
            args: Vec::new(),
            cols: 100,
            rows: 30,
            ..SpawnSpec::default()
        };
        hspec
            .env_overrides
            .insert("HOME".into(), tmp.path().to_string_lossy().into_owned());
        let Ok(hpty) = PtySession::spawn(&hspec, None) else {
            panic!("htop spawn failed");
        };
        let mut hterm = TerminalEmulator::new(100, 30, 500);
        let rendered = pump_until(&hpty, &mut hterm, Duration::from_secs(5), |t, _| {
            t.screen.in_alt_screen()
                && (t.screen.screen_text().contains("Mem")
                    || t.screen.screen_text().contains("PID"))
        });
        assert!(rendered, "Htop did not render in alternate screen");
        assert!(hpty.write_input(b"q").is_ok());
        let exited = pump_until(&hpty, &mut hterm, Duration::from_secs(4), |_, exit| {
            exit.is_some()
        });
        assert!(exited, "Htop did not quit cleanly on 'q'");
    }

    // 4. Tmux: runs isolated tmux server (-L banyux_test_sock -f /dev/null), renders command output inside tmux pane
    if is_executable_file(Path::new("/usr/bin/tmux")) {
        let sock_name = format!("banyux_test_{}", std::process::id());
        let tspec = SpawnSpec {
            program: "/usr/bin/tmux".into(),
            args: vec![
                "-L".into(),
                sock_name,
                "-f".into(),
                "/dev/null".into(),
                "new-session".into(),
                "sh -c 'printf TMUX_INNER_OK; sleep 0.3'".into(),
            ],
            cols: 100,
            rows: 28,
            ..SpawnSpec::default()
        };
        let Ok(tpty) = PtySession::spawn(&tspec, None) else {
            panic!("tmux spawn failed");
        };
        let mut tterm = TerminalEmulator::new(100, 28, 500);
        let mut saw_tmux_inner = false;
        let exited = pump_until(&tpty, &mut tterm, Duration::from_secs(6), |t, exit| {
            if t.screen.screen_text().contains("TMUX_INNER_OK") {
                saw_tmux_inner = true;
            }
            exit.is_some()
        });
        assert!(
            exited && saw_tmux_inner,
            "Tmux session compatibility test failed"
        );
    }
}
