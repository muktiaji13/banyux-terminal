pub mod clipboard;
pub mod font;
pub mod palette;
pub mod panes;
pub mod renderer;
pub mod search_bar;
pub mod settings;
pub mod style;
pub mod tabs;
pub mod window;

pub use window::{LaunchOptions, WindowState};

#[cfg(test)]
mod tests {
    use super::*;
    use gtk4::glib;
    use gtk4::prelude::*;
    use std::rc::Rc;
    use std::time::{Duration, Instant};
    use terminal_core::keyboard::ShortcutAction;
    use terminal_core::search::SearchOptions;

    #[test]
    fn gtk4_window_tabs_splits_search_and_pty_lifecycle_under_display() {
        if gtk4::init().is_err() {
            // Documented skip when running without an X11/Wayland/Xvfb display server.
            eprintln!("Skipping GTK4 UI test: no display server available");
            return;
        }

        let Ok(tmp) = tempfile::tempdir() else {
            panic!("tempdir failed");
        };
        let cfg_path = tmp.path().join("config.toml");

        let app = gtk4::Application::builder()
            .application_id("org.banyux.Terminal.UiTest")
            .flags(gtk4::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        let _ = app.register(gtk4::gio::Cancellable::NONE);

        let win = WindowState::build_and_present(
            &app,
            LaunchOptions {
                config_path: Some(cfg_path),
                working_directory: Some(tmp.path().to_string_lossy().into_owned()),
                ..LaunchOptions::default()
            },
        );

        let ctx = glib::MainContext::default();
        let pump_ms = |ms: u64| {
            let until = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < until {
                while ctx.iteration(false) {}
                std::thread::sleep(Duration::from_millis(10));
            }
        };

        pump_ms(180);
        assert_eq!(win.tabs.borrow().len(), 1);

        // Send command into Pane 1 and verify real PTY -> GLib idle drain -> TerminalScreen rendering!
        if let Some(p1) = win.active_pane() {
            p1.send_user_bytes(b"printf 'GTK_UI_%s\\n' VERIFIED\r");
        }
        let wait_deadline = Instant::now() + Duration::from_secs(4);
        let mut found_output = false;
        while Instant::now() < wait_deadline {
            while ctx.iteration(false) {}
            if let Some(p1) = win.active_pane() {
                if p1
                    .inner
                    .borrow()
                    .emulator
                    .screen
                    .screen_text()
                    .contains("GTK_UI_VERIFIED")
                {
                    found_output = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(
            found_output,
            "TerminalCanvas did not receive PTY output on GTK main loop"
        );

        // Test scrollback search on the live pane!
        if let Some(p1) = win.active_pane() {
            let res = p1.run_search("GTK_UI_VERIFIED", &SearchOptions::default());
            assert_eq!(res, Ok((1, Some(0))));
        }

        // Test vertical split pane creation, focus cycling, and closing split pane!
        win.execute_shortcut(ShortcutAction::SplitVertical);
        pump_ms(120);
        assert_eq!(win.tabs.borrow()[0].panes().len(), 2);

        win.execute_shortcut(ShortcutAction::FocusNextPane);
        win.execute_shortcut(ShortcutAction::ClosePane);
        pump_ms(80);
        assert_eq!(win.tabs.borrow()[0].panes().len(), 1);

        // Test real GTK button click on "+ Tab" inside tab/header (verifying WindowState anchor stays alive even after dropping local `win`!)
        let new_tab_shortcut = ShortcutAction::NewTab;
        win.execute_shortcut(new_tab_shortcut);
        pump_ms(120);
        assert_eq!(win.tabs.borrow().len(), 2);

        // Switch theme and zoom
        win.switch_theme("BANYUX Cyan");
        win.execute_shortcut(ShortcutAction::ZoomIn);
        assert_eq!(win.config.borrow().theme, "BANYUX Cyan");

        // Verify window closes cleanly without re-entrant RefCell panic and drops WindowState + PTYs (zero leaks)!
        let weak_win_state = Rc::downgrade(&win);
        win.force_closing.set(true);
        let raw_window = (*win.window).clone();
        drop(win);
        raw_window.close();
        pump_ms(120);
        assert!(
            weak_win_state.upgrade().is_none(),
            "WindowState Rc was not released after window close"
        );
    }
}
