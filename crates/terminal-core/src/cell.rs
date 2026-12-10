use bitflags::bitflags;
use serde::{Deserialize, Serialize};
use unicode_width::UnicodeWidthChar;

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct CellAttrs: u16 {
        const BOLD          = 1 << 0;
        const DIM           = 1 << 1;
        const ITALIC        = 1 << 2;
        const REVERSE       = 1 << 3;
        const STRIKETHROUGH = 1 << 4;
        const HIDDEN        = 1 << 5;
        const BLINK         = 1 << 6;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum UnderlineStyle {
    #[default]
    None,
    Single,
    Double,
    Curly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Color {
    #[default]
    DefaultFg,
    DefaultBg,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CellWidth {
    #[default]
    Normal,
    Wide,
    WideSpacer,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Grapheme {
    Single(char),
    Cluster(Box<str>),
}

impl Default for Grapheme {
    fn default() -> Self {
        Self::Single(' ')
    }
}

impl Grapheme {
    pub fn as_str_into<'a>(&'a self, scratch: &'a mut [u8; 4]) -> &'a str {
        match self {
            Self::Single(c) => c.encode_utf8(scratch),
            Self::Cluster(s) => s.as_ref(),
        }
    }

    pub fn push_to_string(&self, out: &mut String) {
        match self {
            Self::Single(c) => out.push(*c),
            Self::Cluster(s) => out.push_str(s),
        }
    }

    pub fn append_combining(&mut self, mark: char) {
        const MAX_COMBINING_LEN: usize = 32;
        match self {
            Self::Single(base) => {
                let mut s = String::with_capacity(base.len_utf8() + mark.len_utf8());
                s.push(*base);
                s.push(mark);
                *self = Self::Cluster(s.into_boxed_str());
            }
            Self::Cluster(existing) => {
                if existing.len() + mark.len_utf8() <= MAX_COMBINING_LEN {
                    let mut s = String::with_capacity(existing.len() + mark.len_utf8());
                    s.push_str(existing);
                    s.push(mark);
                    *self = Self::Cluster(s.into_boxed_str());
                }
            }
        }
    }

    pub fn is_space(&self) -> bool {
        matches!(self, Self::Single(' '))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CellStyle {
    pub fg: Color,
    pub bg: Color,
    pub underline_color: Option<Color>,
    pub attrs: CellAttrs,
    pub underline: UnderlineStyle,
    pub hyperlink_id: u16,
}

impl Default for CellStyle {
    fn default() -> Self {
        Self {
            fg: Color::DefaultFg,
            bg: Color::DefaultBg,
            underline_color: None,
            attrs: CellAttrs::empty(),
            underline: UnderlineStyle::None,
            hyperlink_id: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub grapheme: Grapheme,
    pub style: CellStyle,
    pub width: CellWidth,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            grapheme: Grapheme::Single(' '),
            style: CellStyle::default(),
            width: CellWidth::Normal,
        }
    }
}

impl Cell {
    pub fn blank_with_bg(bg: Color) -> Self {
        Self {
            grapheme: Grapheme::Single(' '),
            style: CellStyle {
                bg,
                ..CellStyle::default()
            },
            width: CellWidth::Normal,
        }
    }

    pub fn spacer(style: CellStyle) -> Self {
        Self {
            grapheme: Grapheme::Single(' '),
            style,
            width: CellWidth::WideSpacer,
        }
    }

    pub fn reset(&mut self, bg: Color) {
        self.grapheme = Grapheme::Single(' ');
        self.style = CellStyle {
            bg,
            ..CellStyle::default()
        };
        self.width = CellWidth::Normal;
    }

    pub fn plain_char_or_str(&self) -> String {
        let mut s = String::new();
        self.grapheme.push_to_string(&mut s);
        s
    }
}

#[derive(Debug, Clone)]
pub struct Row {
    pub cells: Vec<Cell>,
    pub wrapped: bool,
    pub dirty_gen: u64,
}

impl Row {
    pub fn new(cols: usize, dirty_gen: u64) -> Self {
        Self {
            cells: vec![Cell::default(); cols.max(1)],
            wrapped: false,
            dirty_gen,
        }
    }

    pub fn clear(&mut self, bg: Color, dirty_gen: u64) {
        for cell in &mut self.cells {
            cell.reset(bg);
        }
        self.wrapped = false;
        self.dirty_gen = dirty_gen;
    }

    pub fn resize(&mut self, new_cols: usize, dirty_gen: u64) {
        let target = new_cols.max(1);
        if self.cells.len() > target {
            self.cells.truncate(target);
            if let Some(last) = self.cells.last_mut() {
                if last.width == CellWidth::Wide {
                    last.reset(last.style.bg);
                }
            }
        } else if self.cells.len() < target {
            self.cells.resize(target, Cell::default());
        }
        self.dirty_gen = dirty_gen;
    }

    pub fn plain_text_trimmed(&self) -> String {
        let mut end = self.cells.len();
        while end > 0 {
            let c = &self.cells[end - 1];
            if c.width == CellWidth::Normal && c.grapheme.is_space() {
                end -= 1;
            } else {
                break;
            }
        }
        let mut out = String::with_capacity(end);
        for cell in &self.cells[..end] {
            if cell.width != CellWidth::WideSpacer {
                cell.grapheme.push_to_string(&mut out);
            }
        }
        out
    }

    pub fn plain_text_with_column_map(&self) -> (String, Vec<usize>) {
        let mut out = String::with_capacity(self.cells.len());
        let mut byte_to_col = Vec::with_capacity(self.cells.len() + 1);
        for (col, cell) in self.cells.iter().enumerate() {
            if cell.width == CellWidth::WideSpacer {
                continue;
            }
            let start_len = out.len();
            cell.grapheme.push_to_string(&mut out);
            let added = out.len() - start_len;
            for _ in 0..added {
                byte_to_col.push(col);
            }
        }
        byte_to_col.push(self.cells.len());
        (out, byte_to_col)
    }

    pub fn approx_heap_bytes(&self) -> usize {
        let base = self.cells.capacity() * std::mem::size_of::<Cell>();
        let extra: usize = self
            .cells
            .iter()
            .map(|c| match &c.grapheme {
                Grapheme::Single(_) => 0,
                Grapheme::Cluster(s) => s.len(),
            })
            .sum();
        base + extra
    }
}

pub fn char_display_width(ch: char) -> usize {
    if ch == '\0' {
        return 0;
    }
    UnicodeWidthChar::width(ch).unwrap_or(0)
}
