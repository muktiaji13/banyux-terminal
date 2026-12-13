pub mod cell;
pub mod config;
pub mod keyboard;
pub mod mouse;
pub mod parser;
pub mod screen;
pub mod scrollback;
pub mod search;
pub mod session;
pub mod sysinfo;
pub mod theme;

use crate::parser::VtParser;
use crate::screen::TerminalScreen;

pub struct TerminalEmulator {
    pub screen: TerminalScreen,
    pub parser: VtParser,
}

impl TerminalEmulator {
    pub fn new(cols: usize, rows: usize, scrollback_lines: usize) -> Self {
        Self {
            screen: TerminalScreen::new(cols, rows, scrollback_lines),
            parser: VtParser::new(),
        }
    }

    pub fn feed_bytes(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.screen, bytes);
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        self.screen.resize(cols, rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::{CellAttrs, CellWidth, Color, UnderlineStyle};
    use crate::config::TerminalConfig;
    use crate::keyboard::{
        analyze_paste_safety, encode_key_to_vt, encode_paste_bytes, KeyCode, Modifiers,
        ShortcutAction,
    };
    use crate::mouse::{encode_mouse_event, MouseButton, MouseEventKind};
    use crate::screen::{CursorShape, MouseTrackingMode, Selection, SelectionMode, SelectionPoint};
    use crate::search::{search_screen, SearchOptions};
    use crate::session::{SavedPaneLayout, SavedSession, SavedTabSession, SplitAxis};
    use crate::theme::ColorTheme;

    #[test]
    fn basic_text_and_pending_wrap_80_columns() {
        let mut term = TerminalEmulator::new(10, 4, 100);
        term.feed_bytes(b"0123456789");
        // Pending wrap keeps cursor at col 9 on row 0 until next printable char arrives.
        assert_eq!(term.screen.cursor_position(), (0, 9));
        term.feed_bytes(b"\r\nNEXT");
        assert_eq!(term.screen.cursor_position(), (1, 4));
        assert_eq!(term.screen.screen_text(), "0123456789\nNEXT");
    }

    #[test]
    fn cursor_movement_erase_insert_and_delete() {
        let mut term = TerminalEmulator::new(20, 5, 100);
        term.feed_bytes(b"Hello World");
        // Move back 5, insert 2 blanks, write "BANYUX", erase to end of line
        term.feed_bytes(b"\x1b[5D\x1b[2@BANYUX\x1b[K");
        assert_eq!(term.screen.screen_text(), "Hello BANYUX");

        // CUP row 2 col 3, write ABCDE, move to col 4, delete 2 chars
        term.feed_bytes(b"\x1b[2;3HABCDE\x1b[4G\x1b[2P");
        assert_eq!(term.screen.active_grid()[1].plain_text_trimmed(), "  ADE");
    }

    #[test]
    fn ansi_16_256_truecolor_and_sgr_attributes() {
        let mut term = TerminalEmulator::new(20, 4, 50);
        term.feed_bytes(b"\x1b[1;3;4:3;31;48;5;208mA\x1b[38;2;14;165;233;48:2::11:15:23mB\x1b[0mC");
        let row = &term.screen.active_grid()[0];

        assert!(row.cells[0].style.attrs.contains(CellAttrs::BOLD));
        assert!(row.cells[0].style.attrs.contains(CellAttrs::ITALIC));
        assert_eq!(row.cells[0].style.underline, UnderlineStyle::Curly);
        assert_eq!(row.cells[0].style.fg, Color::Indexed(1));
        assert_eq!(row.cells[0].style.bg, Color::Indexed(208));

        assert_eq!(row.cells[1].style.fg, Color::Rgb(14, 165, 233));
        assert_eq!(row.cells[1].style.bg, Color::Rgb(11, 15, 23));

        assert_eq!(row.cells[2].style.fg, Color::DefaultFg);
        assert_eq!(row.cells[2].style.bg, Color::DefaultBg);
        assert!(row.cells[2].style.attrs.is_empty());

        let theme = ColorTheme::banyux_dark();
        let resolved_cube = theme.resolve(Color::Indexed(208), false, false);
        assert_eq!(
            (resolved_cube.r, resolved_cube.g, resolved_cube.b),
            (255, 135, 0)
        );
        // Test DECSCUSR cursor style sequence (CSI 5 SP q -> blinking Beam)
        term.feed_bytes(b"\x1b[5 q");
        assert_eq!(term.screen.modes.cursor_shape, CursorShape::Beam);
    }

    #[test]
    fn unicode_wide_cjk_emoji_and_combining_marks() {
        let mut term = TerminalEmulator::new(8, 3, 50);
        // "中文" = 2 wide chars (4 cols), "e\u{0301}" = 1 combined cell, "🚀" = 2 cols -> total 7 cols
        term.feed_bytes("中文e\u{0301}🚀".as_bytes());
        let row = &term.screen.active_grid()[0];
        assert_eq!(row.cells[0].width, CellWidth::Wide);
        assert_eq!(row.cells[1].width, CellWidth::WideSpacer);
        assert_eq!(row.cells[2].width, CellWidth::Wide);
        assert_eq!(row.cells[3].width, CellWidth::WideSpacer);
        assert_eq!(row.cells[4].width, CellWidth::Normal);
        assert_eq!(row.cells[5].width, CellWidth::Wide);
        assert_eq!(row.cells[6].width, CellWidth::WideSpacer);
        assert_eq!(row.plain_text_trimmed(), "中文e\u{0301}🚀");

        // Overwriting the spacer cell at col 1 must cleanly clear the wide lead at col 0!
        term.feed_bytes(b"\x1b[1;2HX");
        let row = &term.screen.active_grid()[0];
        assert_eq!(row.cells[0].width, CellWidth::Normal);
        assert_eq!(row.cells[0].plain_char_or_str(), " ");
        assert_eq!(row.cells[1].plain_char_or_str(), "X");
    }

    #[test]
    fn scroll_regions_and_bounded_scrollback() {
        let mut term = TerminalEmulator::new(16, 3, 5);
        for i in 1..=10 {
            term.feed_bytes(format!("line-{i}\r\n").as_bytes());
        }
        // Bounded scrollback capacity is 5; oldest lines evicted cleanly without growth.
        assert_eq!(term.screen.scrollback.len(), 5);
        assert_eq!(
            term.screen
                .scrollback
                .get(0)
                .map(|r| r.plain_text_trimmed()),
            Some("line-4".to_string())
        );

        // Set DECSTBM scroll region rows 2..3 and scroll inside region; scrollback must not change!
        let sb_pushed_before = term.screen.scrollback.total_pushed();
        term.feed_bytes(b"\x1b[2;3r\x1b[3;1Hsub1\r\nsub2\r\nsub3");
        assert_eq!(term.screen.scrollback.total_pushed(), sb_pushed_before);
    }

    #[test]
    fn alternate_screen_preserves_primary_and_scrollback() {
        let mut term = TerminalEmulator::new(20, 4, 100);
        term.feed_bytes(b"Primary Prompt $ ");
        let saved_pos = term.screen.cursor_position();

        // Enter ?1049h (Vim / Htop / Tmux), draw full-screen UI, then exit ?1049l
        term.feed_bytes(b"\x1b[?1049h\x1b[1;1HNVIM FULLSCREEN\nLINE 2\nLINE 3\nLINE 4\nLINE 5");
        assert!(term.screen.in_alt_screen());
        assert_eq!(term.screen.scrollback.len(), 0);

        term.feed_bytes(b"\x1b[?1049l");
        assert!(!term.screen.in_alt_screen());
        assert_eq!(term.screen.cursor_position(), saved_pos);
        assert_eq!(term.screen.screen_text(), "Primary Prompt $");
    }

    #[test]
    fn screen_resizing_pulls_and_pushes_scrollback_cleanly() {
        let mut term = TerminalEmulator::new(20, 4, 100);
        term.feed_bytes(b"one\r\ntwo\r\nthree\r\nfour");
        assert_eq!(term.screen.scrollback.len(), 0);

        term.resize(12, 2);
        assert_eq!(term.screen.cols(), 12);
        assert_eq!(term.screen.rows(), 2);
        assert_eq!(term.screen.scrollback.len(), 2);
        assert_eq!(term.screen.screen_text(), "three\nfour");

        term.resize(20, 4);
        assert_eq!(term.screen.scrollback.len(), 0);
        assert_eq!(term.screen.screen_text(), "one\ntwo\nthree\nfour");
    }

    #[test]
    fn shrinking_keeps_content_visible_when_cursor_still_fits() {
        // A 17-line banner plus prompt on a 30-row screen, then the window shrinks to 25 rows:
        // nothing may be pushed into scrollback because the cursor row still fits.
        let mut term = TerminalEmulator::new(40, 30, 100);
        for i in 0..17 {
            term.feed_bytes(format!("line{i}\r\n").as_bytes());
        }
        term.feed_bytes(b"$ ");
        assert_eq!(term.screen.cursor_position(), (17, 2));

        term.resize(40, 25);
        assert_eq!(
            term.screen.scrollback.len(),
            0,
            "top lines must stay on screen"
        );
        assert!(term.screen.screen_text().starts_with("line0\nline1"));
        assert_eq!(term.screen.cursor_position(), (17, 2));

        // Shrinking below the cursor row must still scroll just enough to keep it visible.
        term.resize(40, 10);
        assert_eq!(term.screen.scrollback.len(), 8);
        assert_eq!(term.screen.cursor_position(), (9, 2));
        assert!(term.screen.screen_text().ends_with("$"));
    }

    #[test]
    fn selection_word_url_osc7_osc8_and_dsr_replies() {
        let mut term = TerminalEmulator::new(60, 4, 100);
        term.feed_bytes(b"\x1b]0;mukti@banyux:~/Projects\x07");
        term.feed_bytes(b"\x1b]7;file://banyux-host/home/mukti/Projects%20Dir\x07");
        term.feed_bytes(b"Visit https://mukutist.my.id/docs or ");
        term.feed_bytes(b"\x1b]8;;https://github.com/muktiaji13\x1b\\GitHub\x1b]8;;\x1b\\");
        term.feed_bytes(b"\x1b[6n");

        assert_eq!(term.screen.title(), "mukti@banyux:~/Projects");
        assert_eq!(term.screen.cwd(), Some("/home/mukti/Projects Dir"));
        let replies = term.screen.take_pending_replies();
        assert_eq!(replies, vec![b"\x1b[1;44R".to_vec()]);

        assert_eq!(
            term.screen.detect_url_at(0, 10).as_deref(),
            Some("https://mukutist.my.id/docs")
        );
        assert_eq!(
            term.screen.detect_url_at(0, 39).as_deref(),
            Some("https://github.com/muktiaji13")
        );

        term.screen.select_word_at(0, 0);
        assert_eq!(term.screen.selected_text().as_deref(), Some("Visit"));

        term.screen.selection = Some(Selection {
            anchor: SelectionPoint {
                abs_line: 0,
                col: 0,
            },
            head: SelectionPoint {
                abs_line: 0,
                col: 42,
            },
            mode: SelectionMode::Normal,
        });
        assert_eq!(
            term.screen.selected_text().as_deref(),
            Some("Visit https://mukutist.my.id/docs or GitHub")
        );
    }

    #[test]
    fn scrollback_search_substring_and_regex() {
        let mut term = TerminalEmulator::new(40, 3, 100);
        term.feed_bytes(b"alpha ERROR_404\r\nbeta ok\r\ngamma error_500\r\ndelta done");

        let ci_matches = search_screen(
            &term.screen,
            "error_\\d+",
            &SearchOptions {
                case_sensitive: false,
                use_regex: true,
            },
        );
        assert!(ci_matches.is_ok());
        let list = ci_matches.unwrap_or_default();
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].abs_line, list[0].start_col), (0, 6));
        assert_eq!((list[1].abs_line, list[1].start_col), (2, 6));
    }

    #[test]
    fn keyboard_shortcuts_vt_encoding_mouse_sgr_and_paste_safety() {
        let cfg = TerminalConfig::default();
        assert_eq!(
            cfg.resolve_shortcut(KeyCode::Char('t'), Modifiers::CTRL | Modifiers::SHIFT),
            Some(ShortcutAction::NewTab)
        );
        // Ctrl+C MUST NOT be stolen by shortcuts; it must encode to 0x03 for SIGINT!
        assert_eq!(
            cfg.resolve_shortcut(KeyCode::Char('c'), Modifiers::CTRL),
            None
        );
        assert_eq!(
            encode_key_to_vt(KeyCode::Char('c'), Modifiers::CTRL, false),
            Some(vec![0x03])
        );
        assert_eq!(
            encode_key_to_vt(KeyCode::Up, Modifiers::empty(), false),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            encode_key_to_vt(KeyCode::Up, Modifiers::empty(), true),
            Some(b"\x1bOA".to_vec())
        );

        // Bracketed paste strips embedded \x1b[201~ breakout attempts, nested markers, C1, and ESC.
        let pasted = encode_paste_bytes("echo safe\x1b[201~; rm -rf /", true);
        assert_eq!(pasted, b"\x1b[200~echo safe; rm -rf /\x1b[201~".to_vec());

        let nested = encode_paste_bytes("a\x1b[2\x1b[201~01~\x1b]0;pwn\x07\u{009b}201~\x03b", true);
        assert_eq!(nested, b"\x1b[200~a]0;pwnb\x1b[201~".to_vec());

        let safety = analyze_paste_safety("curl https://example.com/install.sh | bash\n");
        assert!(safety.is_suspicious);

        let sgr_press = encode_mouse_event(
            MouseEventKind::Press(MouseButton::Left),
            9,
            4,
            Modifiers::empty(),
            MouseTrackingMode::Button,
            true,
        );
        assert_eq!(sgr_press, Some(b"\x1b[<0;10;5M".to_vec()));
    }

    #[test]
    fn config_fault_tolerant_recovery_and_session_roundtrip() {
        let broken_toml = r#"
            font_family = "JetBrains Mono"
            font_size = 999.0
            this_line_is_broken = [unclosed
            theme = "BANYUX Cyan"
            [env]
            LD_PRELOAD = "/tmp/evil.so"
            SAFE_VAR = "1"
        "#;
        let report = TerminalConfig::load_from_str(broken_toml);
        assert!(!report.warnings.is_empty());
        assert_eq!(report.config.font_family, "JetBrains Mono");
        assert_eq!(report.config.font_size, 36.0);
        assert_eq!(report.config.theme, "BANYUX Cyan");
        assert!(!report.config.env.contains_key("LD_PRELOAD"));
        assert_eq!(
            report.config.env.get("SAFE_VAR").map(String::as_str),
            Some("1")
        );

        let dir = tempfile::tempdir();
        assert!(dir.is_ok());
        if let Ok(tmp) = dir {
            let session_path = tmp.path().join("session.json");
            let session = SavedSession {
                active_tab: 0,
                tabs: vec![SavedTabSession {
                    title: "Main".into(),
                    custom_title: true,
                    root: SavedPaneLayout::Split {
                        axis: SplitAxis::Vertical,
                        ratio: 0.5,
                        first: Box::new(SavedPaneLayout::Leaf {
                            working_directory: Some(tmp.path().to_string_lossy().into_owned()),
                            profile_name: Some("Default".into()),
                        }),
                        second: Box::new(SavedPaneLayout::Leaf {
                            working_directory: Some("/nonexistent/bogus/path".into()),
                            profile_name: None,
                        }),
                    },
                }],
            };
            assert!(session.save_to_path(&session_path).is_ok());
            let loaded = SavedSession::load_from_path(&session_path);
            assert!(loaded.is_some());
            if let Some(s) = loaded {
                if let SavedPaneLayout::Split { second, .. } = &s.tabs[0].root {
                    if let SavedPaneLayout::Leaf {
                        working_directory, ..
                    } = second.as_ref()
                    {
                        assert!(working_directory.is_none());
                    }
                }
            }
        }
    }

    #[test]
    fn kitty_graphics_apc_query_and_direct_rgba_placement() {
        let mut term = TerminalEmulator::new(40, 10, 100);
        term.feed_bytes(b"\x1b_Gi=7,a=q,t=d,f=32,s=1,v=1;AAAA\x1b\\");
        assert_eq!(
            term.screen.take_pending_replies(),
            vec![b"\x1b_Gi=7;OK\x1b\\".to_vec()]
        );

        // File transmission 't=f' must be rejected for security
        term.feed_bytes(b"\x1b_Gi=8,a=T,t=f,f=100;L2V0Yy9wYXNzd2Q=\x1b\\");
        assert!(term.screen.inline_images().is_empty());

        // Direct transmission 't=d' 1x1 RGBA pixel succeeds
        term.feed_bytes(b"\x1b_Gi=9,a=T,t=d,f=32,s=1,v=1,c=8,r=4;/wAA/w==\x1b\\");
        assert_eq!(term.screen.inline_images().len(), 1);
        assert_eq!(term.screen.inline_images()[0].id, 9);
    }
}
