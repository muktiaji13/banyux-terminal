use crate::screen::TerminalScreen;

const MAX_CSI_PARAMS: usize = 32;
const MAX_CSI_SUBPARAMS: usize = 8;
const MAX_OSC_BYTES: usize = 64 * 1024;
const MAX_APC_BYTES: usize = 6 * 1024 * 1024;
const MAX_DCS_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParserState {
    Ground,
    Escape,
    EscapeIntermediate,
    CsiEntry,
    CsiParam,
    CsiIgnore,
    OscString,
    OscEsc,
    ApcString,
    ApcEsc,
    DcsString,
    DcsEsc,
}

#[derive(Debug, Clone)]
pub struct VtParser {
    state: ParserState,
    utf8_buf: [u8; 4],
    utf8_len: usize,
    utf8_expected: usize,

    csi_private: Option<u8>,
    csi_intermediates: Vec<u8>,
    csi_params: Vec<Vec<u16>>,
    csi_cur_num: Option<u16>,
    csi_next_is_subparam: bool,

    esc_intermediates: Vec<u8>,
    string_buf: Vec<u8>,
    string_overflowed: bool,
}

impl Default for VtParser {
    fn default() -> Self {
        Self::new()
    }
}

impl VtParser {
    pub fn new() -> Self {
        Self {
            state: ParserState::Ground,
            utf8_buf: [0; 4],
            utf8_len: 0,
            utf8_expected: 0,
            csi_private: None,
            csi_intermediates: Vec::with_capacity(4),
            csi_params: Vec::with_capacity(8),
            csi_cur_num: None,
            csi_next_is_subparam: false,
            esc_intermediates: Vec::with_capacity(4),
            string_buf: Vec::new(),
            string_overflowed: false,
        }
    }

    pub fn advance(&mut self, screen: &mut TerminalScreen, bytes: &[u8]) {
        for &byte in bytes {
            self.advance_byte(screen, byte);
        }
    }

    fn advance_byte(&mut self, screen: &mut TerminalScreen, byte: u8) {
        if self.utf8_expected > 0 {
            if (byte & 0b1100_0000) == 0b1000_0000 {
                self.utf8_buf[self.utf8_len] = byte;
                self.utf8_len += 1;
                if self.utf8_len == self.utf8_expected {
                    let ch = std::str::from_utf8(&self.utf8_buf[..self.utf8_len])
                        .ok()
                        .and_then(|s| s.chars().next())
                        .unwrap_or('\u{FFFD}');
                    self.utf8_len = 0;
                    self.utf8_expected = 0;
                    screen.put_char(ch);
                }
                return;
            }
            // Interrupted UTF-8 sequence: emit replacement and fall through to process byte!
            self.utf8_len = 0;
            self.utf8_expected = 0;
            screen.put_char('\u{FFFD}');
        }

        // String states handle their own terminators (BEL, ST = ESC \, CAN, SUB).
        match self.state {
            ParserState::OscString => {
                match byte {
                    0x07 => {
                        self.finish_osc(screen);
                        self.state = ParserState::Ground;
                    }
                    0x1B => self.state = ParserState::OscEsc,
                    0x18 | 0x1A => {
                        self.string_buf.clear();
                        self.state = ParserState::Ground;
                    }
                    _ => {
                        if !self.string_overflowed {
                            if self.string_buf.len() < MAX_OSC_BYTES {
                                self.string_buf.push(byte);
                            } else {
                                self.string_overflowed = true;
                                self.string_buf.clear();
                            }
                        }
                    }
                }
                return;
            }
            ParserState::OscEsc => {
                if byte == b'\\' {
                    self.finish_osc(screen);
                    self.state = ParserState::Ground;
                } else {
                    self.string_buf.clear();
                    self.state = ParserState::Escape;
                    self.advance_escape(screen, byte);
                }
                return;
            }
            ParserState::ApcString => {
                match byte {
                    0x1B => self.state = ParserState::ApcEsc,
                    0x07 => {
                        self.finish_apc(screen);
                        self.state = ParserState::Ground;
                    }
                    0x18 | 0x1A => {
                        self.string_buf.clear();
                        self.state = ParserState::Ground;
                    }
                    _ => {
                        if !self.string_overflowed {
                            if self.string_buf.len() < MAX_APC_BYTES {
                                self.string_buf.push(byte);
                            } else {
                                self.string_overflowed = true;
                                self.string_buf.clear();
                            }
                        }
                    }
                }
                return;
            }
            ParserState::ApcEsc => {
                if byte == b'\\' {
                    self.finish_apc(screen);
                    self.state = ParserState::Ground;
                } else {
                    self.string_buf.clear();
                    self.state = ParserState::Escape;
                    self.advance_escape(screen, byte);
                }
                return;
            }
            ParserState::DcsString => {
                match byte {
                    0x1B => self.state = ParserState::DcsEsc,
                    0x18 | 0x1A => {
                        self.string_buf.clear();
                        self.state = ParserState::Ground;
                    }
                    _ => {
                        if self.string_buf.len() < MAX_DCS_BYTES {
                            self.string_buf.push(byte);
                        }
                    }
                }
                return;
            }
            ParserState::DcsEsc => {
                if byte == b'\\' {
                    self.string_buf.clear();
                    self.state = ParserState::Ground;
                } else {
                    self.string_buf.clear();
                    self.state = ParserState::Escape;
                    self.advance_escape(screen, byte);
                }
                return;
            }
            _ => {}
        }

        // Anywhere C0 controls (executed even mid-CSI, matching DEC VT behavior).
        match byte {
            0x1B => {
                self.esc_intermediates.clear();
                self.state = ParserState::Escape;
                return;
            }
            0x18 | 0x1A => {
                self.state = ParserState::Ground;
                return;
            }
            0x00..=0x1F => {
                self.execute_c0(screen, byte);
                return;
            }
            0x7F => return,
            _ => {}
        }

        match self.state {
            ParserState::Ground => {
                if byte < 0x80 {
                    screen.put_char(byte as char);
                } else if (byte & 0b1110_0000) == 0b1100_0000 {
                    self.utf8_buf[0] = byte;
                    self.utf8_len = 1;
                    self.utf8_expected = 2;
                } else if (byte & 0b1111_0000) == 0b1110_0000 {
                    self.utf8_buf[0] = byte;
                    self.utf8_len = 1;
                    self.utf8_expected = 3;
                } else if (byte & 0b1111_1000) == 0b1111_0000 {
                    self.utf8_buf[0] = byte;
                    self.utf8_len = 1;
                    self.utf8_expected = 4;
                } else {
                    screen.put_char('\u{FFFD}');
                }
            }
            ParserState::Escape => self.advance_escape(screen, byte),
            ParserState::EscapeIntermediate => {
                if (0x20..=0x2F).contains(&byte) {
                    if self.esc_intermediates.len() < 4 {
                        self.esc_intermediates.push(byte);
                    }
                } else if (0x30..=0x7E).contains(&byte) {
                    if self.esc_intermediates.as_slice() == b"#" && byte == b'8' {
                        // DECALN screen alignment test pattern
                        let rows = screen.rows();
                        let cols = screen.cols();
                        screen.move_cursor_to(1, 1);
                        for r in 0..rows {
                            screen.move_cursor_to(r + 1, 1);
                            for _ in 0..cols {
                                screen.put_char('E');
                            }
                        }
                        screen.move_cursor_to(1, 1);
                    }
                    self.state = ParserState::Ground;
                } else {
                    self.state = ParserState::Ground;
                }
            }
            ParserState::CsiEntry | ParserState::CsiParam => self.advance_csi(screen, byte),
            ParserState::CsiIgnore => {
                if (0x40..=0x7E).contains(&byte) {
                    self.state = ParserState::Ground;
                }
            }
            ParserState::OscString
            | ParserState::OscEsc
            | ParserState::ApcString
            | ParserState::ApcEsc
            | ParserState::DcsString
            | ParserState::DcsEsc => {}
        }
    }

    fn execute_c0(&mut self, screen: &mut TerminalScreen, byte: u8) {
        match byte {
            0x07 => screen.ring_bell(),
            0x08 => screen.backspace(),
            0x09 => screen.tab_forward(1),
            0x0A..=0x0C => screen.linefeed(),
            0x0D => screen.carriage_return(),
            _ => {}
        }
    }

    fn advance_escape(&mut self, screen: &mut TerminalScreen, byte: u8) {
        match byte {
            b'[' => {
                self.csi_private = None;
                self.csi_intermediates.clear();
                self.csi_params.clear();
                self.csi_cur_num = None;
                self.csi_next_is_subparam = false;
                self.state = ParserState::CsiEntry;
            }
            b']' => {
                self.string_buf.clear();
                self.string_overflowed = false;
                self.state = ParserState::OscString;
            }
            b'_' => {
                self.string_buf.clear();
                self.string_overflowed = false;
                self.state = ParserState::ApcString;
            }
            b'P' | b'^' | b'X' => {
                self.string_buf.clear();
                self.string_overflowed = false;
                self.state = ParserState::DcsString;
            }
            0x20..=0x2F => {
                self.esc_intermediates.clear();
                self.esc_intermediates.push(byte);
                self.state = ParserState::EscapeIntermediate;
            }
            b'7' => {
                screen.save_cursor();
                self.state = ParserState::Ground;
            }
            b'8' => {
                screen.restore_cursor();
                self.state = ParserState::Ground;
            }
            b'D' => {
                screen.index_down();
                self.state = ParserState::Ground;
            }
            b'E' => {
                screen.carriage_return();
                screen.index_down();
                self.state = ParserState::Ground;
            }
            b'H' => {
                screen.set_tab_stop();
                self.state = ParserState::Ground;
            }
            b'M' => {
                screen.reverse_index();
                self.state = ParserState::Ground;
            }
            b'=' => {
                screen.modes.app_keypad = true;
                self.state = ParserState::Ground;
            }
            b'>' => {
                screen.modes.app_keypad = false;
                self.state = ParserState::Ground;
            }
            b'c' => {
                screen.full_reset();
                self.state = ParserState::Ground;
            }
            _ => {
                self.state = ParserState::Ground;
            }
        }
    }

    fn advance_csi(&mut self, screen: &mut TerminalScreen, byte: u8) {
        match byte {
            b'0'..=b'9' => {
                self.state = ParserState::CsiParam;
                let digit = (byte - b'0') as u16;
                let cur = self.csi_cur_num.unwrap_or(0);
                self.csi_cur_num = Some(cur.saturating_mul(10).saturating_add(digit));
            }
            b';' => {
                self.state = ParserState::CsiParam;
                self.push_csi_number();
                self.csi_next_is_subparam = false;
            }
            b':' => {
                self.state = ParserState::CsiParam;
                self.push_csi_number();
                self.csi_next_is_subparam = true;
            }
            b'?' | b'>' | b'<' | b'=' => {
                if self.state == ParserState::CsiEntry && self.csi_private.is_none() {
                    self.csi_private = Some(byte);
                    self.state = ParserState::CsiParam;
                } else {
                    self.state = ParserState::CsiIgnore;
                }
            }
            0x20..=0x2F => {
                if self.csi_intermediates.len() < 4 {
                    self.csi_intermediates.push(byte);
                }
                self.state = ParserState::CsiParam;
            }
            0x40..=0x7E => {
                if self.csi_cur_num.is_some()
                    || !self.csi_params.is_empty()
                    || self.csi_next_is_subparam
                {
                    self.push_csi_number();
                }
                self.csi_next_is_subparam = false;
                self.dispatch_csi(screen, byte);
                self.state = ParserState::Ground;
            }
            _ => {
                self.state = ParserState::CsiIgnore;
            }
        }
    }

    fn push_csi_number(&mut self) {
        let val = self.csi_cur_num.take().unwrap_or(0);
        if self.csi_next_is_subparam {
            if let Some(last) = self.csi_params.last_mut() {
                if last.len() < MAX_CSI_SUBPARAMS {
                    last.push(val);
                }
                return;
            }
        }
        if self.csi_params.len() < MAX_CSI_PARAMS {
            self.csi_params.push(vec![val]);
        }
    }

    fn param(&self, idx: usize, default: u16) -> usize {
        self.csi_params
            .get(idx)
            .and_then(|v| v.first())
            .copied()
            .map(|v| if v == 0 { default } else { v })
            .unwrap_or(default) as usize
    }

    fn raw_param(&self, idx: usize, default: u16) -> u16 {
        self.csi_params
            .get(idx)
            .and_then(|v| v.first())
            .copied()
            .unwrap_or(default)
    }

    fn dispatch_csi(&mut self, screen: &mut TerminalScreen, final_byte: u8) {
        if self.csi_intermediates.as_slice() == b" " && final_byte == b'q' {
            screen.set_cursor_style_code(self.raw_param(0, 0));
            return;
        }
        if !self.csi_intermediates.is_empty() {
            return;
        }

        if let Some(priv_marker) = self.csi_private {
            match (priv_marker, final_byte) {
                (b'?', b'h') => {
                    for p in &self.csi_params {
                        if let Some(&mode) = p.first() {
                            screen.set_dec_private_mode(mode, true);
                        }
                    }
                }
                (b'?', b'l') => {
                    for p in &self.csi_params {
                        if let Some(&mode) = p.first() {
                            screen.set_dec_private_mode(mode, false);
                        }
                    }
                }
                (b'>', b'c') => {
                    screen.push_reply(b"\x1b[>1;10;0c".to_vec());
                }
                _ => {}
            }
            return;
        }

        match final_byte {
            b'A' => screen.move_cursor_up(self.param(0, 1)),
            b'B' | b'e' => screen.move_cursor_down(self.param(0, 1)),
            b'C' | b'a' => screen.move_cursor_forward(self.param(0, 1)),
            b'D' => screen.move_cursor_backward(self.param(0, 1)),
            b'E' => {
                screen.move_cursor_down(self.param(0, 1));
                screen.carriage_return();
            }
            b'F' => {
                screen.move_cursor_up(self.param(0, 1));
                screen.carriage_return();
            }
            b'G' | b'`' => screen.set_cursor_col(self.param(0, 1)),
            b'H' | b'f' => {
                let row = self.param(0, 1);
                let col = self.param(1, 1);
                screen.move_cursor_to(row, col);
            }
            b'I' => screen.tab_forward(self.param(0, 1)),
            b'J' => screen.erase_in_display(self.raw_param(0, 0)),
            b'K' => screen.erase_in_line(self.raw_param(0, 0)),
            b'L' => screen.insert_lines(self.param(0, 1)),
            b'M' => screen.delete_lines(self.param(0, 1)),
            b'P' => screen.delete_chars(self.param(0, 1)),
            b'S' => screen.scroll_up(self.param(0, 1)),
            b'T' => screen.scroll_down(self.param(0, 1)),
            b'X' => screen.erase_chars(self.param(0, 1)),
            b'Z' => screen.tab_backward(self.param(0, 1)),
            b'@' => screen.insert_blank_chars(self.param(0, 1)),
            b'c' => {
                if self.raw_param(0, 0) == 0 {
                    screen.push_reply(b"\x1b[?62;22c".to_vec());
                }
            }
            b'd' => screen.set_cursor_row(self.param(0, 1)),
            b'g' => screen.clear_tab_stop(self.raw_param(0, 0)),
            b'h' => {
                for p in &self.csi_params {
                    if let Some(&mode) = p.first() {
                        screen.set_ansi_mode(mode, true);
                    }
                }
            }
            b'l' => {
                for p in &self.csi_params {
                    if let Some(&mode) = p.first() {
                        screen.set_ansi_mode(mode, false);
                    }
                }
            }
            b'm' => screen.apply_sgr(&self.csi_params),
            b'n' => match self.raw_param(0, 0) {
                5 => screen.push_reply(b"\x1b[0n".to_vec()),
                6 => {
                    let (r, c) = screen.cursor_position();
                    let reply = format!("\x1b[{};{}R", r + 1, c + 1);
                    screen.push_reply(reply.into_bytes());
                }
                _ => {}
            },
            b'r' => {
                let top = self.raw_param(0, 1) as usize;
                let bottom = self.raw_param(1, 0) as usize;
                screen.set_scroll_region(top, bottom);
            }
            b's' => screen.save_cursor(),
            b'u' => screen.restore_cursor(),
            _ => {}
        }
    }

    fn finish_osc(&mut self, screen: &mut TerminalScreen) {
        if !self.string_overflowed {
            if let Ok(s) = std::str::from_utf8(&self.string_buf) {
                screen.handle_osc(s);
            }
        }
        self.string_buf.clear();
        self.string_overflowed = false;
    }

    fn finish_apc(&mut self, screen: &mut TerminalScreen) {
        if !self.string_overflowed {
            if let Ok(s) = std::str::from_utf8(&self.string_buf) {
                screen.handle_apc(s);
            }
        }
        self.string_buf.clear();
        self.string_overflowed = false;
    }
}
