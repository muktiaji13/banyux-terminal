use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::cell::{
    char_display_width, Cell, CellAttrs, CellStyle, CellWidth, Color, Grapheme, Row, UnderlineStyle,
};
use crate::scrollback::{ScrollbackBuffer, DEFAULT_SCROLLBACK_LINES};

const MAX_HYPERLINKS: usize = 1024;
const MAX_INLINE_IMAGES: usize = 32;
const MAX_TOTAL_IMAGE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CursorShape {
    #[default]
    Block,
    Beam,
    Underline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseTrackingMode {
    #[default]
    Off,
    X10,
    Button,
    ButtonMotion,
    AnyMotion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectionPoint {
    pub abs_line: usize,
    pub col: usize,
}

impl SelectionPoint {
    pub fn ordered(a: Self, b: Self) -> (Self, Self) {
        if (a.abs_line, a.col) <= (b.abs_line, b.col) {
            (a, b)
        } else {
            (b, a)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectionMode {
    #[default]
    Normal,
    Word,
    Line,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub anchor: SelectionPoint,
    pub head: SelectionPoint,
    pub mode: SelectionMode,
}

impl Selection {
    pub fn bounds(&self) -> (SelectionPoint, SelectionPoint) {
        SelectionPoint::ordered(self.anchor, self.head)
    }

    pub fn contains(&self, abs_line: usize, col: usize) -> bool {
        let (start, end) = self.bounds();
        if abs_line < start.abs_line || abs_line > end.abs_line {
            return false;
        }
        if start.abs_line == end.abs_line {
            return col >= start.col && col <= end.col;
        }
        if abs_line == start.abs_line {
            return col >= start.col;
        }
        if abs_line == end.abs_line {
            return col <= end.col;
        }
        true
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineImageFormat {
    Png,
    Rgba { width: u32, height: u32 },
    Rgb { width: u32, height: u32 },
}

#[derive(Debug, Clone)]
pub struct InlineImage {
    pub id: u32,
    pub abs_line: usize,
    pub col: usize,
    pub cols: usize,
    pub rows: usize,
    pub format: InlineImageFormat,
    pub data: Arc<Vec<u8>>,
}

#[derive(Debug, Clone, Default)]
struct PendingGraphicsChunk {
    id: u32,
    action: char,
    format_code: u32,
    width: u32,
    height: u32,
    cols: usize,
    rows: usize,
    quiet: u8,
    raw_b64: String,
}

#[derive(Debug, Clone, Copy)]
struct CursorSavepoint {
    row: usize,
    col: usize,
    style: CellStyle,
    origin_mode: bool,
    autowrap: bool,
    pending_wrap: bool,
}

impl Default for CursorSavepoint {
    fn default() -> Self {
        Self {
            row: 0,
            col: 0,
            style: CellStyle::default(),
            origin_mode: false,
            autowrap: true,
            pending_wrap: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TerminalModes {
    pub app_cursor: bool,
    pub app_keypad: bool,
    pub origin_mode: bool,
    pub autowrap: bool,
    pub insert_mode: bool,
    pub newline_mode: bool,
    pub cursor_visible: bool,
    pub cursor_blink: bool,
    pub cursor_shape: CursorShape,
    pub bracketed_paste: bool,
    pub focus_events: bool,
    pub mouse_mode: MouseTrackingMode,
    pub sgr_mouse: bool,
    pub reverse_screen: bool,
}

impl Default for TerminalModes {
    fn default() -> Self {
        Self {
            app_cursor: false,
            app_keypad: false,
            origin_mode: false,
            autowrap: true,
            insert_mode: false,
            newline_mode: false,
            cursor_visible: true,
            cursor_blink: true,
            cursor_shape: CursorShape::Block,
            bracketed_paste: false,
            focus_events: false,
            mouse_mode: MouseTrackingMode::Off,
            sgr_mouse: false,
            reverse_screen: false,
        }
    }
}

pub struct TerminalScreen {
    cols: usize,
    rows: usize,
    primary: Vec<Row>,
    alternate: Vec<Row>,
    in_alt_screen: bool,
    pub scrollback: ScrollbackBuffer,
    scroll_offset: usize,

    cursor_row: usize,
    cursor_col: usize,
    pending_wrap: bool,
    current_style: CellStyle,

    primary_save: CursorSavepoint,
    alt_save: CursorSavepoint,

    scroll_top: usize,
    scroll_bottom: usize,
    tab_stops: Vec<bool>,

    pub modes: TerminalModes,
    pub selection: Option<Selection>,

    dirty_counter: u64,
    title: String,
    cwd: Option<String>,
    bell_pending: bool,
    allow_osc52_write: bool,
    osc52_pending: Option<String>,
    pending_replies: Vec<Vec<u8>>,

    hyperlinks: HashMap<u16, String>,
    hyperlink_rev: HashMap<String, u16>,
    next_hyperlink_id: u16,

    inline_images: Vec<InlineImage>,
    pending_gfx: Option<PendingGraphicsChunk>,
}

impl TerminalScreen {
    pub fn new(cols: usize, rows: usize, scrollback_capacity: usize) -> Self {
        let cols = cols.max(2);
        let rows = rows.max(1);
        let mut dirty_counter = 1u64;
        let primary = (0..rows)
            .map(|_| {
                dirty_counter += 1;
                Row::new(cols, dirty_counter)
            })
            .collect();
        let alternate = (0..rows)
            .map(|_| {
                dirty_counter += 1;
                Row::new(cols, dirty_counter)
            })
            .collect();

        let mut tab_stops = vec![false; cols];
        for i in (8..cols).step_by(8) {
            tab_stops[i] = true;
        }

        Self {
            cols,
            rows,
            primary,
            alternate,
            in_alt_screen: false,
            scrollback: ScrollbackBuffer::new(scrollback_capacity),
            scroll_offset: 0,
            cursor_row: 0,
            cursor_col: 0,
            pending_wrap: false,
            current_style: CellStyle::default(),
            primary_save: CursorSavepoint::default(),
            alt_save: CursorSavepoint::default(),
            scroll_top: 0,
            scroll_bottom: rows - 1,
            tab_stops,
            modes: TerminalModes::default(),
            selection: None,
            dirty_counter,
            title: String::new(),
            cwd: None,
            bell_pending: false,
            allow_osc52_write: false,
            osc52_pending: None,
            pending_replies: Vec::new(),
            hyperlinks: HashMap::new(),
            hyperlink_rev: HashMap::new(),
            next_hyperlink_id: 1,
            inline_images: Vec::new(),
            pending_gfx: None,
        }
    }

    pub fn with_default_scrollback(cols: usize, rows: usize) -> Self {
        Self::new(cols, rows, DEFAULT_SCROLLBACK_LINES)
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn cursor_position(&self) -> (usize, usize) {
        (self.cursor_row, self.cursor_col)
    }

    pub fn in_alt_screen(&self) -> bool {
        self.in_alt_screen
    }

    pub fn current_style(&self) -> CellStyle {
        self.current_style
    }

    pub fn dirty_generation(&self) -> u64 {
        self.dirty_counter
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn cwd(&self) -> Option<&str> {
        self.cwd.as_deref()
    }

    pub fn set_allow_osc52_write(&mut self, allow: bool) {
        self.allow_osc52_write = allow;
    }

    pub fn take_osc52_clipboard(&mut self) -> Option<String> {
        self.osc52_pending.take()
    }

    pub fn take_bell(&mut self) -> bool {
        let rang = self.bell_pending;
        self.bell_pending = false;
        rang
    }

    pub fn take_pending_replies(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.pending_replies)
    }

    pub fn inline_images(&self) -> &[InlineImage] {
        &self.inline_images
    }

    pub fn hyperlink_url(&self, id: u16) -> Option<&str> {
        if id == 0 {
            None
        } else {
            self.hyperlinks.get(&id).map(String::as_str)
        }
    }

    pub fn scroll_offset(&self) -> usize {
        if self.in_alt_screen {
            0
        } else {
            self.scroll_offset.min(self.scrollback.len())
        }
    }

    pub fn set_scroll_offset(&mut self, offset: usize) {
        if self.in_alt_screen {
            self.scroll_offset = 0;
        } else {
            self.scroll_offset = offset.min(self.scrollback.len());
        }
        self.bump_dirty();
    }

    pub fn scroll_viewport_delta(&mut self, delta_lines: isize) {
        if self.in_alt_screen {
            return;
        }
        let cur = self.scroll_offset() as isize;
        let next = (cur + delta_lines).clamp(0, self.scrollback.len() as isize) as usize;
        if next != self.scroll_offset {
            self.scroll_offset = next;
            self.bump_dirty();
        }
    }

    pub fn scroll_to_top(&mut self) {
        self.set_scroll_offset(self.scrollback.len());
    }

    pub fn scroll_to_bottom(&mut self) {
        self.set_scroll_offset(0);
    }

    pub fn clear_scrollback(&mut self) {
        self.scrollback.clear();
        self.scroll_offset = 0;
        self.selection = None;
        self.inline_images.clear();
        self.bump_dirty();
    }

    pub fn total_lines(&self) -> usize {
        if self.in_alt_screen {
            self.rows
        } else {
            self.scrollback.len() + self.rows
        }
    }

    pub fn viewport_start_abs_line(&self) -> usize {
        if self.in_alt_screen {
            0
        } else {
            self.scrollback.len().saturating_sub(self.scroll_offset())
        }
    }

    pub fn line_at_abs(&self, abs_line: usize) -> Option<&Row> {
        if self.in_alt_screen {
            self.alternate.get(abs_line)
        } else {
            let sb_len = self.scrollback.len();
            if abs_line < sb_len {
                self.scrollback.get(abs_line)
            } else {
                self.primary.get(abs_line - sb_len)
            }
        }
    }

    pub fn visible_row(&self, viewport_row: usize) -> Option<(usize, &Row)> {
        if viewport_row >= self.rows {
            return None;
        }
        let abs_line = self.viewport_start_abs_line() + viewport_row;
        self.line_at_abs(abs_line).map(|row| (abs_line, row))
    }

    pub fn active_grid(&self) -> &[Row] {
        if self.in_alt_screen {
            &self.alternate
        } else {
            &self.primary
        }
    }

    fn active_grid_mut(&mut self) -> &mut Vec<Row> {
        if self.in_alt_screen {
            &mut self.alternate
        } else {
            &mut self.primary
        }
    }

    fn bump_dirty(&mut self) -> u64 {
        self.dirty_counter = self.dirty_counter.wrapping_add(1);
        self.dirty_counter
    }

    fn touch_row(&mut self, row_idx: usize) {
        let gen = self.bump_dirty();
        let grid = if self.in_alt_screen {
            &mut self.alternate
        } else {
            &mut self.primary
        };
        if let Some(r) = grid.get_mut(row_idx) {
            r.dirty_gen = gen;
        }
    }

    pub fn resize(&mut self, new_cols: usize, new_rows: usize) {
        let new_cols = new_cols.max(2);
        let new_rows = new_rows.max(1);
        if new_cols == self.cols && new_rows == self.rows {
            return;
        }

        let gen = self.bump_dirty();
        for row in &mut self.primary {
            row.resize(new_cols, gen);
        }
        for row in &mut self.alternate {
            row.resize(new_cols, gen);
        }

        if new_rows < self.rows {
            let excess = self.rows - new_rows;
            if !self.in_alt_screen {
                // Scroll only as much as needed to keep the cursor visible; rows below
                // the cursor are simply truncated, never the content above it.
                let pushable = (self.cursor_row + 1).saturating_sub(new_rows).min(excess);
                for _ in 0..pushable {
                    let removed = self.primary.remove(0);
                    self.scrollback.push(removed);
                }
                self.cursor_row = self.cursor_row.saturating_sub(pushable);
                self.primary.truncate(new_rows);
            } else {
                self.primary.truncate(new_rows);
            }
            self.alternate.truncate(new_rows);
        } else if new_rows > self.rows {
            let needed = new_rows - self.rows;
            if !self.in_alt_screen {
                // Pull back lines from scrollback if cursor was near bottom, else append blank rows.
                let mut pulled = 0usize;
                while pulled < needed && self.cursor_row + 1 >= self.rows + pulled {
                    if let Some(mut restored) = self.scrollback.pop_newest() {
                        restored.resize(new_cols, gen);
                        self.primary.insert(0, restored);
                        self.cursor_row += 1;
                        pulled += 1;
                    } else {
                        break;
                    }
                }
                while self.primary.len() < new_rows {
                    self.primary.push(Row::new(new_cols, gen));
                }
            } else {
                while self.primary.len() < new_rows {
                    self.primary.push(Row::new(new_cols, gen));
                }
            }
            while self.alternate.len() < new_rows {
                self.alternate.push(Row::new(new_cols, gen));
            }
        }

        self.cols = new_cols;
        self.rows = new_rows;
        self.cursor_row = self.cursor_row.min(self.rows - 1);
        self.cursor_col = self.cursor_col.min(self.cols - 1);
        self.pending_wrap = false;
        self.scroll_top = 0;
        self.scroll_bottom = self.rows - 1;
        self.scroll_offset = self.scroll_offset.min(self.scrollback.len());

        self.tab_stops = vec![false; self.cols];
        for i in (8..self.cols).step_by(8) {
            self.tab_stops[i] = true;
        }
    }

    pub fn full_reset(&mut self) {
        let gen = self.bump_dirty();
        for row in &mut self.primary {
            row.clear(Color::DefaultBg, gen);
        }
        for row in &mut self.alternate {
            row.clear(Color::DefaultBg, gen);
        }
        self.in_alt_screen = false;
        self.cursor_row = 0;
        self.cursor_col = 0;
        self.pending_wrap = false;
        self.current_style = CellStyle::default();
        self.primary_save = CursorSavepoint::default();
        self.alt_save = CursorSavepoint::default();
        self.scroll_top = 0;
        self.scroll_bottom = self.rows - 1;
        self.scroll_offset = 0;
        self.modes = TerminalModes::default();
        self.selection = None;
        self.inline_images.clear();
        self.pending_gfx = None;
        self.tab_stops = vec![false; self.cols];
        for i in (8..self.cols).step_by(8) {
            self.tab_stops[i] = true;
        }
    }

    fn clean_wide_neighbors(&mut self, row_idx: usize, col_idx: usize) {
        let bg = self.current_style.bg;
        let cols = self.cols;
        let grid = self.active_grid_mut();
        let Some(row) = grid.get_mut(row_idx) else {
            return;
        };
        if col_idx >= row.cells.len() {
            return;
        }
        match row.cells[col_idx].width {
            CellWidth::Wide => {
                if col_idx + 1 < cols {
                    row.cells[col_idx + 1].reset(bg);
                }
            }
            CellWidth::WideSpacer => {
                if col_idx > 0 {
                    row.cells[col_idx - 1].reset(bg);
                }
            }
            CellWidth::Normal => {}
        }
    }

    pub fn put_char(&mut self, ch: char) {
        let width = char_display_width(ch);
        if width == 0 {
            self.append_combining_mark(ch);
            return;
        }

        if self.pending_wrap {
            if self.modes.autowrap {
                let cur_row = self.cursor_row;
                if let Some(r) = self.active_grid_mut().get_mut(cur_row) {
                    r.wrapped = true;
                }
                self.cursor_col = 0;
                self.pending_wrap = false;
                self.index_down();
            } else {
                self.pending_wrap = false;
            }
        }

        if width == 2 && self.cursor_col + 1 >= self.cols {
            if self.modes.autowrap {
                let row_idx = self.cursor_row;
                let last_col = self.cols - 1;
                self.clean_wide_neighbors(row_idx, last_col);
                let bg = self.current_style.bg;
                if let Some(r) = self.active_grid_mut().get_mut(row_idx) {
                    r.cells[last_col].reset(bg);
                    r.wrapped = true;
                }
                self.touch_row(row_idx);
                self.cursor_col = 0;
                self.index_down();
            } else {
                return;
            }
        }

        let row_idx = self.cursor_row;
        let col_idx = self.cursor_col;
        let style = self.current_style;
        let cols = self.cols;

        if self.modes.insert_mode {
            self.insert_blank_chars(width);
        }

        self.clean_wide_neighbors(row_idx, col_idx);
        if width == 2 && col_idx + 1 < cols {
            self.clean_wide_neighbors(row_idx, col_idx + 1);
        }

        if let Some(row) = self.active_grid_mut().get_mut(row_idx) {
            row.cells[col_idx] = Cell {
                grapheme: Grapheme::Single(ch),
                style,
                width: if width == 2 {
                    CellWidth::Wide
                } else {
                    CellWidth::Normal
                },
            };
            if width == 2 && col_idx + 1 < cols {
                row.cells[col_idx + 1] = Cell::spacer(style);
            }
        }
        self.touch_row(row_idx);

        let next_col = col_idx + width;
        if next_col >= self.cols {
            self.cursor_col = self.cols - width.min(self.cols);
            self.pending_wrap = self.modes.autowrap;
        } else {
            self.cursor_col = next_col;
            self.pending_wrap = false;
        }
    }

    fn append_combining_mark(&mut self, mark: char) {
        let row_idx = self.cursor_row;
        let target_col = if self.pending_wrap {
            self.cursor_col
        } else if self.cursor_col > 0 {
            let prev = self.cursor_col - 1;
            let is_spacer = self
                .active_grid()
                .get(row_idx)
                .and_then(|r| r.cells.get(prev))
                .is_some_and(|c| c.width == CellWidth::WideSpacer);
            if is_spacer && prev > 0 {
                prev - 1
            } else {
                prev
            }
        } else {
            return;
        };

        if let Some(row) = self.active_grid_mut().get_mut(row_idx) {
            if let Some(cell) = row.cells.get_mut(target_col) {
                cell.grapheme.append_combining(mark);
            }
        }
        self.touch_row(row_idx);
    }

    pub fn carriage_return(&mut self) {
        self.cursor_col = 0;
        self.pending_wrap = false;
    }

    pub fn linefeed(&mut self) {
        self.pending_wrap = false;
        if self.modes.newline_mode {
            self.cursor_col = 0;
        }
        self.index_down();
    }

    pub fn index_down(&mut self) {
        self.pending_wrap = false;
        if self.cursor_row == self.scroll_bottom {
            self.scroll_up_region(self.scroll_top, self.scroll_bottom, 1);
        } else if self.cursor_row + 1 < self.rows {
            self.cursor_row += 1;
        }
    }

    pub fn reverse_index(&mut self) {
        self.pending_wrap = false;
        if self.cursor_row == self.scroll_top {
            self.scroll_down_region(self.scroll_top, self.scroll_bottom, 1);
        } else {
            self.cursor_row = self.cursor_row.saturating_sub(1);
        }
    }

    pub fn backspace(&mut self) {
        self.pending_wrap = false;
        self.cursor_col = self.cursor_col.saturating_sub(1);
    }

    pub fn tab_forward(&mut self, count: usize) {
        self.pending_wrap = false;
        for _ in 0..count.max(1) {
            let mut c = self.cursor_col + 1;
            while c < self.cols && !self.tab_stops.get(c).copied().unwrap_or(false) {
                c += 1;
            }
            self.cursor_col = c.min(self.cols - 1);
        }
    }

    pub fn tab_backward(&mut self, count: usize) {
        self.pending_wrap = false;
        for _ in 0..count.max(1) {
            if self.cursor_col == 0 {
                break;
            }
            let mut c = self.cursor_col - 1;
            while c > 0 && !self.tab_stops.get(c).copied().unwrap_or(false) {
                c -= 1;
            }
            self.cursor_col = c;
        }
    }

    pub fn set_tab_stop(&mut self) {
        if let Some(slot) = self.tab_stops.get_mut(self.cursor_col) {
            *slot = true;
        }
    }

    pub fn clear_tab_stop(&mut self, mode: u16) {
        match mode {
            0 => {
                if let Some(slot) = self.tab_stops.get_mut(self.cursor_col) {
                    *slot = false;
                }
            }
            3 => {
                self.tab_stops.fill(false);
            }
            _ => {}
        }
    }

    pub fn ring_bell(&mut self) {
        self.bell_pending = true;
    }

    pub fn scroll_up(&mut self, count: usize) {
        self.scroll_up_region(self.scroll_top, self.scroll_bottom, count);
    }

    pub fn scroll_down(&mut self, count: usize) {
        self.scroll_down_region(self.scroll_top, self.scroll_bottom, count);
    }

    pub fn scroll_up_region(&mut self, top: usize, bottom: usize, count: usize) {
        if top > bottom || bottom >= self.rows || count == 0 {
            return;
        }
        let region_len = bottom - top + 1;
        let actual = count.min(region_len);
        let bg = self.current_style.bg;
        let cols = self.cols;
        let is_full_primary = !self.in_alt_screen && top == 0 && bottom + 1 == self.rows;

        for _ in 0..actual {
            let gen = self.bump_dirty();
            if is_full_primary {
                let evicted_row = self.primary.remove(0);
                let mut blank = Row::new(cols, gen);
                blank.clear(bg, gen);
                self.primary.push(blank);
                let sb_was_scrolled = self.scroll_offset > 0;
                let ring_evicted = self.scrollback.push(evicted_row);
                if ring_evicted {
                    if let Some(sel) = &mut self.selection {
                        sel.anchor.abs_line = sel.anchor.abs_line.saturating_sub(1);
                        sel.head.abs_line = sel.head.abs_line.saturating_sub(1);
                    }
                    self.inline_images.retain_mut(|img| {
                        if img.abs_line == 0 {
                            false
                        } else {
                            img.abs_line -= 1;
                            true
                        }
                    });
                }
                if sb_was_scrolled {
                    self.scroll_offset = (self.scroll_offset + 1).min(self.scrollback.len());
                }
            } else {
                let grid = self.active_grid_mut();
                let mut recycled = grid.remove(top);
                recycled.clear(bg, gen);
                grid.insert(bottom, recycled);
            }
        }
    }

    pub fn scroll_down_region(&mut self, top: usize, bottom: usize, count: usize) {
        if top > bottom || bottom >= self.rows || count == 0 {
            return;
        }
        let region_len = bottom - top + 1;
        let actual = count.min(region_len);
        let bg = self.current_style.bg;
        for _ in 0..actual {
            let gen = self.bump_dirty();
            let grid = self.active_grid_mut();
            let mut recycled = grid.remove(bottom);
            recycled.clear(bg, gen);
            grid.insert(top, recycled);
        }
    }

    pub fn move_cursor_to(&mut self, row_1based: usize, col_1based: usize) {
        self.pending_wrap = false;
        let (min_row, max_row) = if self.modes.origin_mode {
            (self.scroll_top, self.scroll_bottom)
        } else {
            (0, self.rows - 1)
        };
        let target_row = min_row.saturating_add(row_1based.saturating_sub(1));
        self.cursor_row = target_row.clamp(min_row, max_row);
        self.cursor_col = col_1based.saturating_sub(1).min(self.cols - 1);
    }

    pub fn move_cursor_up(&mut self, count: usize) {
        self.pending_wrap = false;
        let min_row = if self.cursor_row >= self.scroll_top {
            self.scroll_top
        } else {
            0
        };
        self.cursor_row = self.cursor_row.saturating_sub(count.max(1)).max(min_row);
    }

    pub fn move_cursor_down(&mut self, count: usize) {
        self.pending_wrap = false;
        let max_row = if self.cursor_row <= self.scroll_bottom {
            self.scroll_bottom
        } else {
            self.rows - 1
        };
        self.cursor_row = (self.cursor_row + count.max(1)).min(max_row);
    }

    pub fn move_cursor_forward(&mut self, count: usize) {
        self.pending_wrap = false;
        self.cursor_col = (self.cursor_col + count.max(1)).min(self.cols - 1);
    }

    pub fn move_cursor_backward(&mut self, count: usize) {
        self.pending_wrap = false;
        self.cursor_col = self.cursor_col.saturating_sub(count.max(1));
    }

    pub fn set_cursor_col(&mut self, col_1based: usize) {
        self.pending_wrap = false;
        self.cursor_col = col_1based.saturating_sub(1).min(self.cols - 1);
    }

    pub fn set_cursor_row(&mut self, row_1based: usize) {
        let col = self.cursor_col + 1;
        self.move_cursor_to(row_1based, col);
    }

    pub fn set_scroll_region(&mut self, top_1based: usize, bottom_1based: usize) {
        let top = top_1based.saturating_sub(1);
        let bottom = if bottom_1based == 0 {
            self.rows - 1
        } else {
            bottom_1based.saturating_sub(1).min(self.rows - 1)
        };
        if top < bottom {
            self.scroll_top = top;
            self.scroll_bottom = bottom;
        } else {
            self.scroll_top = 0;
            self.scroll_bottom = self.rows - 1;
        }
        self.move_cursor_to(1, 1);
    }

    pub fn erase_in_line(&mut self, mode: u16) {
        self.pending_wrap = false;
        let row_idx = self.cursor_row;
        let (start, end) = match mode {
            0 => (self.cursor_col, self.cols),
            1 => (0, (self.cursor_col + 1).min(self.cols)),
            2 => (0, self.cols),
            _ => return,
        };
        if start < self.cols {
            self.clean_wide_neighbors(row_idx, start);
        }
        if end > 0 && end <= self.cols {
            self.clean_wide_neighbors(row_idx, end - 1);
        }
        let bg = self.current_style.bg;
        let cols = self.cols;
        if let Some(row) = self.active_grid_mut().get_mut(row_idx) {
            for cell in &mut row.cells[start..end] {
                cell.reset(bg);
            }
            if end == cols {
                row.wrapped = false;
            }
        }
        self.touch_row(row_idx);
    }

    pub fn erase_in_display(&mut self, mode: u16) {
        self.pending_wrap = false;
        let bg = self.current_style.bg;
        match mode {
            0 => {
                self.erase_in_line(0);
                let gen = self.bump_dirty();
                let start_row = self.cursor_row + 1;
                let rows = self.rows;
                for r in &mut self.active_grid_mut()[start_row..rows] {
                    r.clear(bg, gen);
                }
            }
            1 => {
                self.erase_in_line(1);
                let gen = self.bump_dirty();
                let end_row = self.cursor_row;
                for r in &mut self.active_grid_mut()[0..end_row] {
                    r.clear(bg, gen);
                }
            }
            2 => {
                let gen = self.bump_dirty();
                for r in self.active_grid_mut().iter_mut() {
                    r.clear(bg, gen);
                }
            }
            3 => {
                self.clear_scrollback();
            }
            _ => {}
        }
    }

    pub fn erase_chars(&mut self, count: usize) {
        self.pending_wrap = false;
        let row_idx = self.cursor_row;
        let start = self.cursor_col;
        let end = (start + count.max(1)).min(self.cols);
        self.clean_wide_neighbors(row_idx, start);
        if end > 0 {
            self.clean_wide_neighbors(row_idx, end - 1);
        }
        let bg = self.current_style.bg;
        if let Some(row) = self.active_grid_mut().get_mut(row_idx) {
            for cell in &mut row.cells[start..end] {
                cell.reset(bg);
            }
        }
        self.touch_row(row_idx);
    }

    pub fn insert_blank_chars(&mut self, count: usize) {
        self.pending_wrap = false;
        let row_idx = self.cursor_row;
        let col_idx = self.cursor_col;
        let count = count.max(1).min(self.cols - col_idx);
        self.clean_wide_neighbors(row_idx, col_idx);
        let bg = self.current_style.bg;
        let cols = self.cols;
        if let Some(row) = self.active_grid_mut().get_mut(row_idx) {
            for _ in 0..count {
                row.cells.insert(col_idx, Cell::blank_with_bg(bg));
            }
            row.cells.truncate(cols);
            if let Some(last) = row.cells.last_mut() {
                if last.width == CellWidth::Wide {
                    last.reset(bg);
                }
            }
            row.wrapped = false;
        }
        self.touch_row(row_idx);
    }

    pub fn delete_chars(&mut self, count: usize) {
        self.pending_wrap = false;
        let row_idx = self.cursor_row;
        let col_idx = self.cursor_col;
        let count = count.max(1).min(self.cols - col_idx);
        self.clean_wide_neighbors(row_idx, col_idx);
        if col_idx + count < self.cols {
            self.clean_wide_neighbors(row_idx, col_idx + count);
        }
        let bg = self.current_style.bg;
        let cols = self.cols;
        if let Some(row) = self.active_grid_mut().get_mut(row_idx) {
            row.cells.drain(col_idx..col_idx + count);
            while row.cells.len() < cols {
                row.cells.push(Cell::blank_with_bg(bg));
            }
            row.wrapped = false;
        }
        self.touch_row(row_idx);
    }

    pub fn insert_lines(&mut self, count: usize) {
        if self.cursor_row < self.scroll_top || self.cursor_row > self.scroll_bottom {
            return;
        }
        self.pending_wrap = false;
        self.scroll_down_region(self.cursor_row, self.scroll_bottom, count.max(1));
    }

    pub fn delete_lines(&mut self, count: usize) {
        if self.cursor_row < self.scroll_top || self.cursor_row > self.scroll_bottom {
            return;
        }
        self.pending_wrap = false;
        self.scroll_up_region(self.cursor_row, self.scroll_bottom, count.max(1));
    }

    pub fn save_cursor(&mut self) {
        let sp = CursorSavepoint {
            row: self.cursor_row,
            col: self.cursor_col,
            style: self.current_style,
            origin_mode: self.modes.origin_mode,
            autowrap: self.modes.autowrap,
            pending_wrap: self.pending_wrap,
        };
        if self.in_alt_screen {
            self.alt_save = sp;
        } else {
            self.primary_save = sp;
        }
    }

    pub fn restore_cursor(&mut self) {
        let sp = if self.in_alt_screen {
            self.alt_save
        } else {
            self.primary_save
        };
        self.cursor_row = sp.row.min(self.rows - 1);
        self.cursor_col = sp.col.min(self.cols - 1);
        self.current_style = sp.style;
        self.modes.origin_mode = sp.origin_mode;
        self.modes.autowrap = sp.autowrap;
        self.pending_wrap = sp.pending_wrap;
    }

    pub fn enter_alt_screen(&mut self, clear: bool) {
        if !self.in_alt_screen {
            self.in_alt_screen = true;
            self.scroll_offset = 0;
            self.selection = None;
            self.scroll_top = 0;
            self.scroll_bottom = self.rows - 1;
            if clear {
                let gen = self.bump_dirty();
                for r in &mut self.alternate {
                    r.clear(Color::DefaultBg, gen);
                }
                self.cursor_row = 0;
                self.cursor_col = 0;
                self.pending_wrap = false;
            } else {
                self.bump_dirty();
            }
        }
    }

    pub fn leave_alt_screen(&mut self) {
        if self.in_alt_screen {
            self.in_alt_screen = false;
            self.selection = None;
            self.scroll_top = 0;
            self.scroll_bottom = self.rows - 1;
            self.pending_wrap = false;
            self.bump_dirty();
        }
    }

    pub fn set_dec_private_mode(&mut self, mode: u16, enable: bool) {
        match mode {
            1 => self.modes.app_cursor = enable,
            5 => {
                self.modes.reverse_screen = enable;
                self.bump_dirty();
            }
            6 => {
                self.modes.origin_mode = enable;
                self.move_cursor_to(1, 1);
            }
            7 => self.modes.autowrap = enable,
            9 => {
                self.modes.mouse_mode = if enable {
                    MouseTrackingMode::X10
                } else {
                    MouseTrackingMode::Off
                };
            }
            12 => self.modes.cursor_blink = enable,
            25 => {
                self.modes.cursor_visible = enable;
                self.bump_dirty();
            }
            47 | 1047 => {
                if enable {
                    self.enter_alt_screen(mode == 1047);
                } else {
                    self.leave_alt_screen();
                }
            }
            1000 => {
                self.modes.mouse_mode = if enable {
                    MouseTrackingMode::Button
                } else {
                    MouseTrackingMode::Off
                };
            }
            1002 => {
                self.modes.mouse_mode = if enable {
                    MouseTrackingMode::ButtonMotion
                } else {
                    MouseTrackingMode::Off
                };
            }
            1003 => {
                self.modes.mouse_mode = if enable {
                    MouseTrackingMode::AnyMotion
                } else {
                    MouseTrackingMode::Off
                };
            }
            1004 => self.modes.focus_events = enable,
            1006 => self.modes.sgr_mouse = enable,
            1048 => {
                if enable {
                    self.save_cursor();
                } else {
                    self.restore_cursor();
                }
            }
            1049 => {
                if enable {
                    self.save_cursor();
                    self.enter_alt_screen(true);
                } else {
                    self.leave_alt_screen();
                    self.restore_cursor();
                }
            }
            2004 => self.modes.bracketed_paste = enable,
            _ => {}
        }
    }

    pub fn set_ansi_mode(&mut self, mode: u16, enable: bool) {
        match mode {
            4 => self.modes.insert_mode = enable,
            20 => self.modes.newline_mode = enable,
            _ => {}
        }
    }

    pub fn set_cursor_style_code(&mut self, ps: u16) {
        match ps {
            0 | 1 => {
                self.modes.cursor_shape = CursorShape::Block;
                self.modes.cursor_blink = true;
            }
            2 => {
                self.modes.cursor_shape = CursorShape::Block;
                self.modes.cursor_blink = false;
            }
            3 => {
                self.modes.cursor_shape = CursorShape::Underline;
                self.modes.cursor_blink = true;
            }
            4 => {
                self.modes.cursor_shape = CursorShape::Underline;
                self.modes.cursor_blink = false;
            }
            5 => {
                self.modes.cursor_shape = CursorShape::Beam;
                self.modes.cursor_blink = true;
            }
            6 => {
                self.modes.cursor_shape = CursorShape::Beam;
                self.modes.cursor_blink = false;
            }
            _ => {}
        }
        self.bump_dirty();
    }

    pub fn apply_sgr(&mut self, params: &[Vec<u16>]) {
        if params.is_empty() {
            let link = self.current_style.hyperlink_id;
            self.current_style = CellStyle {
                hyperlink_id: link,
                ..CellStyle::default()
            };
            return;
        }

        let mut i = 0usize;
        while i < params.len() {
            let sub = &params[i];
            let code = sub.first().copied().unwrap_or(0);
            match code {
                0 => {
                    let link = self.current_style.hyperlink_id;
                    self.current_style = CellStyle {
                        hyperlink_id: link,
                        ..CellStyle::default()
                    };
                }
                1 => self.current_style.attrs.insert(CellAttrs::BOLD),
                2 => self.current_style.attrs.insert(CellAttrs::DIM),
                3 => self.current_style.attrs.insert(CellAttrs::ITALIC),
                4 => {
                    self.current_style.underline = match sub.get(1).copied() {
                        Some(0) => UnderlineStyle::None,
                        Some(2) => UnderlineStyle::Double,
                        Some(3) => UnderlineStyle::Curly,
                        _ => UnderlineStyle::Single,
                    };
                }
                5 | 6 => self.current_style.attrs.insert(CellAttrs::BLINK),
                7 => self.current_style.attrs.insert(CellAttrs::REVERSE),
                8 => self.current_style.attrs.insert(CellAttrs::HIDDEN),
                9 => self.current_style.attrs.insert(CellAttrs::STRIKETHROUGH),
                21 => self.current_style.underline = UnderlineStyle::Double,
                22 => {
                    self.current_style
                        .attrs
                        .remove(CellAttrs::BOLD | CellAttrs::DIM);
                }
                23 => self.current_style.attrs.remove(CellAttrs::ITALIC),
                24 => self.current_style.underline = UnderlineStyle::None,
                25 => self.current_style.attrs.remove(CellAttrs::BLINK),
                27 => self.current_style.attrs.remove(CellAttrs::REVERSE),
                28 => self.current_style.attrs.remove(CellAttrs::HIDDEN),
                29 => self.current_style.attrs.remove(CellAttrs::STRIKETHROUGH),
                30..=37 => self.current_style.fg = Color::Indexed((code - 30) as u8),
                39 => self.current_style.fg = Color::DefaultFg,
                40..=47 => self.current_style.bg = Color::Indexed((code - 40) as u8),
                49 => self.current_style.bg = Color::DefaultBg,
                59 => self.current_style.underline_color = None,
                90..=97 => self.current_style.fg = Color::Indexed((code - 90 + 8) as u8),
                100..=107 => self.current_style.bg = Color::Indexed((code - 100 + 8) as u8),
                38 | 48 | 58 => {
                    if let Some((color, consumed)) = parse_extended_color(params, i) {
                        match code {
                            38 => self.current_style.fg = color,
                            48 => self.current_style.bg = color,
                            58 => self.current_style.underline_color = Some(color),
                            _ => {}
                        }
                        i += consumed;
                        continue;
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }

    pub fn push_reply(&mut self, bytes: Vec<u8>) {
        if self.pending_replies.len() < 64 {
            self.pending_replies.push(bytes);
        }
    }

    pub fn handle_osc(&mut self, payload: &str) {
        let Some((code_str, rest)) = payload.split_once(';') else {
            return;
        };
        match code_str {
            "0" | "2" => {
                // Sanitize control characters out of window title.
                let clean: String = rest.chars().filter(|c| !c.is_control()).take(256).collect();
                self.title = clean;
            }
            "7" => {
                if let Some(path) = parse_osc7_file_uri(rest) {
                    self.cwd = Some(path);
                }
            }
            "8" => {
                if let Some((_params, uri)) = rest.split_once(';') {
                    self.set_active_hyperlink(uri);
                }
            }
            "52" => {
                if !self.allow_osc52_write {
                    return;
                }
                if let Some((_targets, b64)) = rest.split_once(';') {
                    if b64 != "?" && b64.len() <= 1_400_000 {
                        if let Ok(decoded) =
                            base64::engine::general_purpose::STANDARD.decode(b64.trim())
                        {
                            if let Ok(text) = String::from_utf8(decoded) {
                                self.osc52_pending = Some(text);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn set_active_hyperlink(&mut self, uri: &str) {
        let trimmed = uri.trim();
        if trimmed.is_empty() || trimmed.len() > 2048 || !is_safe_hyperlink_uri(trimmed) {
            self.current_style.hyperlink_id = 0;
            return;
        }
        if let Some(&existing_id) = self.hyperlink_rev.get(trimmed) {
            self.current_style.hyperlink_id = existing_id;
            return;
        }
        if self.hyperlinks.len() >= MAX_HYPERLINKS {
            self.hyperlinks.clear();
            self.hyperlink_rev.clear();
            self.next_hyperlink_id = 1;
        }
        let id = self.next_hyperlink_id;
        self.next_hyperlink_id = self.next_hyperlink_id.wrapping_add(1).max(1);
        self.hyperlinks.insert(id, trimmed.to_string());
        self.hyperlink_rev.insert(trimmed.to_string(), id);
        self.current_style.hyperlink_id = id;
    }

    pub fn handle_apc(&mut self, payload: &str) {
        let Some(gfx) = payload.strip_prefix('G') else {
            return;
        };
        let (header, b64_part) = match gfx.split_once(';') {
            Some((h, b)) => (h, b),
            None => (gfx, ""),
        };

        let mut action: Option<char> = None;
        let mut transmission = 'd';
        let mut format_code: Option<u32> = None;
        let mut id: Option<u32> = None;
        let mut more = false;
        let mut quiet = 0u8;
        let mut width = 0u32;
        let mut height = 0u32;
        let mut cols = 0usize;
        let mut rows = 0usize;

        for kv in header.split(',') {
            let Some((k, v)) = kv.split_once('=') else {
                continue;
            };
            match k {
                "a" => action = v.chars().next(),
                "t" => transmission = v.chars().next().unwrap_or('d'),
                "f" => format_code = v.parse::<u32>().ok(),
                "i" => id = v.parse::<u32>().ok(),
                "m" => more = v == "1",
                "q" => quiet = v.parse::<u8>().unwrap_or(0),
                "s" => width = v.parse::<u32>().unwrap_or(0),
                "v" => height = v.parse::<u32>().unwrap_or(0),
                "c" => cols = v.parse::<usize>().unwrap_or(0),
                "r" => rows = v.parse::<usize>().unwrap_or(0),
                _ => {}
            }
        }

        if action == Some('d') {
            self.inline_images.clear();
            self.pending_gfx = None;
            self.bump_dirty();
            return;
        }

        // Security: only direct base64 payload transmission ('d') is accepted; never read host files ('f'/'t'/'s') from terminal output!
        if transmission != 'd' {
            if quiet < 2 {
                let img_id = id.unwrap_or(1);
                self.push_reply(
                    format!("\x1b_Gi={img_id};EBADF:Direct transmission only\x1b\\").into_bytes(),
                );
            }
            return;
        }

        let mut chunk = self
            .pending_gfx
            .take()
            .unwrap_or_else(|| PendingGraphicsChunk {
                id: id.unwrap_or(1),
                action: action.unwrap_or('T'),
                format_code: format_code.unwrap_or(32),
                width,
                height,
                cols,
                rows,
                quiet,
                raw_b64: String::new(),
            });
        if let Some(a) = action {
            chunk.action = a;
        }
        if let Some(f) = format_code {
            chunk.format_code = f;
        }
        if let Some(i) = id {
            chunk.id = i;
        }
        if width > 0 {
            chunk.width = width;
        }
        if height > 0 {
            chunk.height = height;
        }
        if cols > 0 {
            chunk.cols = cols;
        }
        if rows > 0 {
            chunk.rows = rows;
        }
        if quiet > 0 {
            chunk.quiet = quiet;
        }

        if chunk.raw_b64.len() + b64_part.len() > 6 * 1024 * 1024 {
            self.pending_gfx = None;
            return;
        }
        chunk.raw_b64.push_str(b64_part.trim());

        if more {
            self.pending_gfx = Some(chunk);
            return;
        }

        if chunk.action == 'q' {
            if chunk.quiet < 2 {
                let img_id = chunk.id;
                self.push_reply(format!("\x1b_Gi={img_id};OK\x1b\\").into_bytes());
            }
            return;
        }

        let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(&chunk.raw_b64) else {
            if chunk.quiet < 2 {
                let img_id = chunk.id;
                self.push_reply(
                    format!("\x1b_Gi={img_id};EINVAL:Invalid base64\x1b\\").into_bytes(),
                );
            }
            return;
        };

        let format = match chunk.format_code {
            100 => InlineImageFormat::Png,
            32 if chunk.width > 0 && chunk.height > 0 => InlineImageFormat::Rgba {
                width: chunk.width,
                height: chunk.height,
            },
            24 if chunk.width > 0 && chunk.height > 0 => InlineImageFormat::Rgb {
                width: chunk.width,
                height: chunk.height,
            },
            _ => return,
        };

        let abs_line = if self.in_alt_screen {
            self.cursor_row
        } else {
            self.scrollback.len() + self.cursor_row
        };
        let span_cols = chunk
            .cols
            .max(8)
            .min(self.cols.saturating_sub(self.cursor_col).max(1));
        let span_rows = chunk.rows.max(4).min(self.rows.max(1));

        while self.inline_images.len() >= MAX_INLINE_IMAGES
            || self
                .inline_images
                .iter()
                .map(|i| i.data.len())
                .sum::<usize>()
                + decoded.len()
                > MAX_TOTAL_IMAGE_BYTES
        {
            if self.inline_images.is_empty() {
                return;
            }
            self.inline_images.remove(0);
        }

        self.inline_images.push(InlineImage {
            id: chunk.id,
            abs_line,
            col: self.cursor_col,
            cols: span_cols,
            rows: span_rows,
            format,
            data: Arc::new(decoded),
        });

        for _ in 0..span_rows {
            self.linefeed();
        }
        self.carriage_return();

        if chunk.quiet == 0 {
            let img_id = chunk.id;
            self.push_reply(format!("\x1b_Gi={img_id};OK\x1b\\").into_bytes());
        }
        self.bump_dirty();
    }

    pub fn select_word_at(&mut self, abs_line: usize, col: usize) {
        let Some(row) = self.line_at_abs(abs_line) else {
            return;
        };
        let col = col.min(row.cells.len().saturating_sub(1));
        let is_word = |c: &Cell| -> bool {
            match &c.grapheme {
                Grapheme::Single(ch) => is_word_char(*ch),
                Grapheme::Cluster(s) => s.chars().next().is_some_and(is_word_char),
            }
        };
        if !is_word(&row.cells[col]) {
            let pt = SelectionPoint { abs_line, col };
            self.selection = Some(Selection {
                anchor: pt,
                head: pt,
                mode: SelectionMode::Word,
            });
            self.bump_dirty();
            return;
        }
        let mut start = col;
        while start > 0 && is_word(&row.cells[start - 1]) {
            start -= 1;
        }
        let mut end = col;
        while end + 1 < row.cells.len()
            && (is_word(&row.cells[end + 1]) || row.cells[end + 1].width == CellWidth::WideSpacer)
        {
            end += 1;
        }
        self.selection = Some(Selection {
            anchor: SelectionPoint {
                abs_line,
                col: start,
            },
            head: SelectionPoint { abs_line, col: end },
            mode: SelectionMode::Word,
        });
        self.bump_dirty();
    }

    pub fn select_line_at(&mut self, abs_line: usize) {
        let total = self.total_lines();
        if abs_line >= total {
            return;
        }
        let mut start_line = abs_line;
        while start_line > 0 {
            let prev_wrapped = self.line_at_abs(start_line - 1).is_some_and(|r| r.wrapped);
            if prev_wrapped {
                start_line -= 1;
            } else {
                break;
            }
        }
        let mut end_line = abs_line;
        while end_line + 1 < total {
            let cur_wrapped = self.line_at_abs(end_line).is_some_and(|r| r.wrapped);
            if cur_wrapped {
                end_line += 1;
            } else {
                break;
            }
        }
        self.selection = Some(Selection {
            anchor: SelectionPoint {
                abs_line: start_line,
                col: 0,
            },
            head: SelectionPoint {
                abs_line: end_line,
                col: self.cols.saturating_sub(1),
            },
            mode: SelectionMode::Line,
        });
        self.bump_dirty();
    }

    pub fn selected_text(&self) -> Option<String> {
        let sel = self.selection?;
        let (start, end) = sel.bounds();
        let total = self.total_lines();
        if start.abs_line >= total {
            return None;
        }
        let last_line = end.abs_line.min(total - 1);
        let mut out = String::new();

        for line_idx in start.abs_line..=last_line {
            let Some(row) = self.line_at_abs(line_idx) else {
                continue;
            };
            let c_start = if line_idx == start.abs_line {
                start.col.min(row.cells.len())
            } else {
                0
            };
            let c_end = if line_idx == last_line {
                (end.col + 1).min(row.cells.len())
            } else {
                row.cells.len()
            };
            if c_start < c_end {
                let mut line_buf = String::new();
                for cell in &row.cells[c_start..c_end] {
                    if cell.width != CellWidth::WideSpacer {
                        cell.grapheme.push_to_string(&mut line_buf);
                    }
                }
                if line_idx < last_line && row.wrapped && c_end == row.cells.len() {
                    out.push_str(&line_buf);
                } else {
                    out.push_str(line_buf.trim_end_matches(' '));
                    if line_idx < last_line {
                        out.push('\n');
                    }
                }
            } else if line_idx < last_line {
                out.push('\n');
            }
        }

        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    }

    pub fn detect_url_at(&self, abs_line: usize, col: usize) -> Option<String> {
        let row = self.line_at_abs(abs_line)?;
        let cell = row.cells.get(col)?;
        if let Some(osc_url) = self.hyperlink_url(cell.style.hyperlink_id) {
            return Some(osc_url.to_string());
        }
        let (text, byte_to_col) = row.plain_text_with_column_map();
        for scheme in ["https://", "http://"] {
            let mut search_from = 0usize;
            while let Some(rel) = text[search_from..].find(scheme) {
                let start_byte = search_from + rel;
                let mut end_byte = start_byte + scheme.len();
                for (offset, ch) in text[end_byte..].char_indices() {
                    if ch.is_whitespace()
                        || matches!(ch, '<' | '>' | '"' | '\'' | '`' | '(' | ')' | '[' | ']')
                    {
                        break;
                    }
                    end_byte = start_byte + scheme.len() + offset + ch.len_utf8();
                }
                while end_byte > start_byte + scheme.len()
                    && text[start_byte..end_byte].ends_with(['.', ',', ';', ':', '!'])
                {
                    end_byte -= 1;
                }
                if end_byte > start_byte + scheme.len() {
                    let start_col = byte_to_col.get(start_byte).copied().unwrap_or(0);
                    let last_col = byte_to_col
                        .get(end_byte.saturating_sub(1))
                        .copied()
                        .unwrap_or(start_col);
                    if col >= start_col && col <= last_col + 1 {
                        return Some(text[start_byte..end_byte].to_string());
                    }
                }
                search_from = end_byte.max(start_byte + scheme.len());
            }
        }
        None
    }

    pub fn screen_text(&self) -> String {
        let mut lines: Vec<String> = self
            .active_grid()
            .iter()
            .map(Row::plain_text_trimmed)
            .collect();
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        lines.join("\n")
    }
}

fn parse_extended_color(params: &[Vec<u16>], idx: usize) -> Option<(Color, usize)> {
    let sub = &params[idx];
    if sub.len() >= 3 && sub[1] == 5 {
        return Some((Color::Indexed(sub[2].min(255) as u8), 1));
    }
    if sub.len() >= 5 && sub[1] == 2 {
        let (r, g, b) = if sub.len() >= 6 {
            (sub[3], sub[4], sub[5])
        } else {
            (sub[2], sub[3], sub[4])
        };
        return Some((
            Color::Rgb(r.min(255) as u8, g.min(255) as u8, b.min(255) as u8),
            1,
        ));
    }

    let mode = params.get(idx + 1).and_then(|v| v.first()).copied()?;
    match mode {
        5 => {
            let c = params.get(idx + 2).and_then(|v| v.first()).copied()?;
            Some((Color::Indexed(c.min(255) as u8), 3))
        }
        2 => {
            let r = params.get(idx + 2).and_then(|v| v.first()).copied()?;
            let g = params.get(idx + 3).and_then(|v| v.first()).copied()?;
            let b = params.get(idx + 4).and_then(|v| v.first()).copied()?;
            Some((
                Color::Rgb(r.min(255) as u8, g.min(255) as u8, b.min(255) as u8),
                5,
            ))
        }
        _ => None,
    }
}

fn parse_osc7_file_uri(uri: &str) -> Option<String> {
    let rest = uri.trim().strip_prefix("file://")?;
    let slash_idx = rest.find('/')?;
    let encoded_path = &rest[slash_idx..];
    let mut bytes = Vec::with_capacity(encoded_path.len());
    let raw = encoded_path.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' && i + 2 < raw.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(raw[i + 1]), hex_nibble(raw[i + 2])) {
                bytes.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        bytes.push(raw[i]);
        i += 1;
    }
    String::from_utf8(bytes).ok().filter(|p| p.starts_with('/'))
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn is_safe_hyperlink_uri(uri: &str) -> bool {
    let lower = uri.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric()
        || matches!(
            ch,
            '_' | '-' | '.' | '/' | '~' | ':' | '@' | '?' | '=' | '&' | '%' | '+'
        )
}
