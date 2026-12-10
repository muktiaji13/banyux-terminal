use std::cell::RefCell;
use std::collections::HashMap;

use gtk4::gdk;
use gtk4::glib;
use gtk4::graphene;
use gtk4::gsk;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;

use terminal_core::cell::{CellAttrs, CellWidth, Grapheme, Row, UnderlineStyle};
use terminal_core::screen::{CursorShape, InlineImage, InlineImageFormat, TerminalScreen};
use terminal_core::search::SearchMatch;
use terminal_core::theme::{ColorTheme, RgbaColor};

use crate::font::FontSet;

pub const CANVAS_PAD_PX: f32 = 6.0;
const MAX_GLYPH_CACHE_ENTRIES: usize = 2048;

mod imp {
    use super::*;

    type SnapshotCallback = Box<dyn Fn(&super::TerminalCanvas, &gtk4::Snapshot)>;
    type ResizeCallback = Box<dyn Fn(i32, i32)>;

    #[derive(Default)]
    pub struct TerminalCanvas {
        pub snapshot_cb: RefCell<Option<SnapshotCallback>>,
        pub resize_cb: RefCell<Option<ResizeCallback>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TerminalCanvas {
        const NAME: &'static str = "BanyuxTerminalCanvas";
        type Type = super::TerminalCanvas;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for TerminalCanvas {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_focusable(true);
            obj.set_can_focus(true);
            obj.set_hexpand(true);
            obj.set_hexpand_set(true);
            obj.set_vexpand(true);
            obj.set_vexpand_set(true);
            obj.set_cursor_from_name(Some("text"));
        }
    }

    impl WidgetImpl for TerminalCanvas {
        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            if let Ok(guard) = self.snapshot_cb.try_borrow() {
                if let Some(cb) = guard.as_ref() {
                    cb(&self.obj(), snapshot);
                }
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            if let Ok(guard) = self.resize_cb.try_borrow() {
                if let Some(cb) = guard.as_ref() {
                    cb(width, height);
                }
            }
        }
    }
}

glib::wrapper! {
    pub struct TerminalCanvas(ObjectSubclass<imp::TerminalCanvas>)
        @extends gtk4::Widget;
}

impl Default for TerminalCanvas {
    fn default() -> Self {
        Self::new()
    }
}

impl TerminalCanvas {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn set_snapshot_handler<F>(&self, handler: F)
    where
        F: Fn(&TerminalCanvas, &gtk4::Snapshot) + 'static,
    {
        if let Ok(mut slot) = self.imp().snapshot_cb.try_borrow_mut() {
            *slot = Some(Box::new(handler));
        }
    }

    pub fn set_resize_handler<F>(&self, handler: F)
    where
        F: Fn(i32, i32) + 'static,
    {
        if let Ok(mut slot) = self.imp().resize_cb.try_borrow_mut() {
            *slot = Some(Box::new(handler));
        }
    }
}

#[derive(Clone)]
struct CachedRowEntry {
    abs_line: usize,
    dirty_gen: u64,
    cols: usize,
    style_epoch: u64,
    node: Option<gsk::RenderNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct GlyphKey {
    text: String,
    rgba: RgbaColor,
    bold: bool,
    italic: bool,
    style_epoch: u64,
}

pub struct RenderCache {
    rows: Vec<Option<CachedRowEntry>>,
    glyphs: HashMap<GlyphKey, gsk::RenderNode>,
    images: HashMap<u32, gdk::Texture>,
    pub style_epoch: u64,
    pub max_cached_rows: usize,
    pub cache_hits: u64,
    pub cache_misses: u64,
}

impl Default for RenderCache {
    fn default() -> Self {
        Self::new(256)
    }
}

impl RenderCache {
    pub fn new(max_cached_rows: usize) -> Self {
        Self {
            rows: Vec::new(),
            glyphs: HashMap::new(),
            images: HashMap::new(),
            style_epoch: 1,
            max_cached_rows: max_cached_rows.clamp(32, 2048),
            cache_hits: 0,
            cache_misses: 0,
        }
    }

    pub fn invalidate_all(&mut self) {
        self.style_epoch = self.style_epoch.wrapping_add(1);
        self.rows.clear();
        self.glyphs.clear();
    }
}

pub struct RenderParams<'a> {
    pub screen: &'a TerminalScreen,
    pub theme: &'a ColorTheme,
    pub fonts: &'a FontSet,
    pub bold_is_bright: bool,
    pub background_opacity: f64,
    pub is_focused: bool,
    pub cursor_blink_on: bool,
    pub search_matches: &'a [SearchMatch],
    pub active_search_idx: Option<usize>,
}

pub fn render_terminal_snapshot(
    widget: &TerminalCanvas,
    snapshot: &gtk4::Snapshot,
    cache: &mut RenderCache,
    params: &RenderParams<'_>,
) {
    let width = widget.width() as f32;
    let height = widget.height() as f32;
    if width <= 1.0 || height <= 1.0 {
        return;
    }

    let screen = params.screen;
    let theme = params.theme;
    let fonts = params.fonts;
    let cell_w = fonts.cell_width;
    let cell_h = fonts.cell_height;
    let cols = screen.cols();
    let vis_rows = screen.rows();

    let base_bg = if screen.modes.reverse_screen {
        theme.foreground
    } else {
        theme
            .background
            .with_alpha(params.background_opacity as f32)
    };
    snapshot.append_color(
        &to_gdk_rgba(base_bg),
        &graphene::Rect::new(0.0, 0.0, width, height),
    );

    if cache.rows.len() != vis_rows.min(cache.max_cached_rows) {
        cache.rows.resize(vis_rows.min(cache.max_cached_rows), None);
    }

    let pango_ctx = widget.pango_context();

    for v_row in 0..vis_rows {
        let Some((abs_line, row)) = screen.visible_row(v_row) else {
            continue;
        };
        let row_y = CANVAS_PAD_PX + (v_row as f32) * cell_h;
        if row_y >= height {
            break;
        }

        let has_selection = screen.selection.is_some_and(|sel| {
            let (s, e) = sel.bounds();
            abs_line >= s.abs_line && abs_line <= e.abs_line
        });
        let has_search = params.search_matches.iter().any(|m| m.abs_line == abs_line);

        if !has_selection && !has_search && v_row < cache.rows.len() {
            if let Some(entry) = &cache.rows[v_row] {
                if entry.abs_line == abs_line
                    && entry.dirty_gen == row.dirty_gen
                    && entry.cols == cols
                    && entry.style_epoch == cache.style_epoch
                {
                    cache.cache_hits = cache.cache_hits.wrapping_add(1);
                    if let Some(node) = &entry.node {
                        snapshot.save();
                        snapshot.translate(&graphene::Point::new(CANVAS_PAD_PX, row_y));
                        snapshot.append_node(node);
                        snapshot.restore();
                    }
                    continue;
                }
            }
        }

        cache.cache_misses = cache.cache_misses.wrapping_add(1);
        let built_node = build_row_render_node(&pango_ctx, cache, row, abs_line, base_bg, params);

        if let Some(node) = &built_node {
            snapshot.save();
            snapshot.translate(&graphene::Point::new(CANVAS_PAD_PX, row_y));
            snapshot.append_node(node);
            snapshot.restore();
        }

        if !has_selection && !has_search && v_row < cache.rows.len() {
            cache.rows[v_row] = Some(CachedRowEntry {
                abs_line,
                dirty_gen: row.dirty_gen,
                cols,
                style_epoch: cache.style_epoch,
                node: built_node,
            });
        }
    }

    // Inline Kitty Graphics Protocol images
    if !screen.inline_images().is_empty() {
        let vp_start = screen.viewport_start_abs_line();
        let vp_end = vp_start + vis_rows;
        for img in screen.inline_images() {
            let img_end = img.abs_line + img.rows;
            if img_end <= vp_start || img.abs_line >= vp_end {
                continue;
            }
            if let Some(tex) = resolve_inline_image_texture(cache, img) {
                let rel_row = img.abs_line as isize - vp_start as isize;
                let dest_x = CANVAS_PAD_PX + (img.col as f32) * cell_w;
                let dest_y = CANVAS_PAD_PX + (rel_row as f32) * cell_h;
                let dest_w = (img.cols as f32) * cell_w;
                let dest_h = (img.rows as f32) * cell_h;
                snapshot.append_texture(&tex, &graphene::Rect::new(dest_x, dest_y, dest_w, dest_h));
            }
        }
    }

    // Active terminal cursor (drawn only when viewing live bottom screen)
    if screen.scroll_offset() == 0 && screen.modes.cursor_visible && params.cursor_blink_on {
        let (c_row, c_col) = screen.cursor_position();
        if c_row < vis_rows && c_col < cols {
            let cx = CANVAS_PAD_PX + (c_col as f32) * cell_w;
            let cy = CANVAS_PAD_PX + (c_row as f32) * cell_h;
            let cursor_cell_span = screen
                .active_grid()
                .get(c_row)
                .and_then(|r| r.cells.get(c_col))
                .map(|c| if c.width == CellWidth::Wide { 2.0 } else { 1.0 })
                .unwrap_or(1.0);
            let cw = cell_w * cursor_cell_span;
            let cursor_rgba = to_gdk_rgba(theme.cursor);

            match screen.modes.cursor_shape {
                CursorShape::Block => {
                    if params.is_focused {
                        snapshot
                            .append_color(&cursor_rgba, &graphene::Rect::new(cx, cy, cw, cell_h));
                        // Draw character underneath in cursor_text color for readability
                        if let Some(cell) = screen
                            .active_grid()
                            .get(c_row)
                            .and_then(|r| r.cells.get(c_col))
                        {
                            if !cell.grapheme.is_space()
                                && !cell.style.attrs.contains(CellAttrs::HIDDEN)
                            {
                                let mut scratch = [0u8; 4];
                                let txt = cell.grapheme.as_str_into(&mut scratch);
                                let layout = pango::Layout::new(&pango_ctx);
                                layout.set_font_description(Some(fonts.desc_for(
                                    cell.style.attrs.contains(CellAttrs::BOLD),
                                    cell.style.attrs.contains(CellAttrs::ITALIC),
                                )));
                                layout.set_text(txt);
                                snapshot.save();
                                snapshot.translate(&graphene::Point::new(cx, cy));
                                snapshot.append_layout(&layout, &to_gdk_rgba(theme.cursor_text));
                                snapshot.restore();
                            }
                        }
                    } else {
                        // Unfocused pane: crisp hollow 1.5px cursor outline
                        let t = 1.5f32;
                        snapshot.append_color(&cursor_rgba, &graphene::Rect::new(cx, cy, cw, t));
                        snapshot.append_color(
                            &cursor_rgba,
                            &graphene::Rect::new(cx, cy + cell_h - t, cw, t),
                        );
                        snapshot
                            .append_color(&cursor_rgba, &graphene::Rect::new(cx, cy, t, cell_h));
                        snapshot.append_color(
                            &cursor_rgba,
                            &graphene::Rect::new(cx + cw - t, cy, t, cell_h),
                        );
                    }
                }
                CursorShape::Beam => {
                    snapshot.append_color(&cursor_rgba, &graphene::Rect::new(cx, cy, 2.0, cell_h));
                }
                CursorShape::Underline => {
                    snapshot.append_color(
                        &cursor_rgba,
                        &graphene::Rect::new(cx, cy + cell_h - 2.0, cw, 2.0),
                    );
                }
            }
        }
    }

    // Proportional Cobalt Blue scrollback thumb indicator on right edge
    let sb_len = screen.scrollback.len();
    if !screen.in_alt_screen() && sb_len > 0 {
        let total = (sb_len + vis_rows) as f32;
        let thumb_h = ((vis_rows as f32 / total) * height).clamp(18.0, height);
        let max_travel = (height - thumb_h).max(0.0);
        let top_ratio = (sb_len.saturating_sub(screen.scroll_offset())) as f32 / (sb_len as f32);
        let thumb_y = top_ratio * max_travel;
        let alpha = if screen.scroll_offset() > 0 {
            0.88
        } else {
            0.36
        };
        snapshot.append_color(
            &gdk::RGBA::new(0.231, 0.510, 0.965, alpha),
            &graphene::Rect::new(width - 5.0, thumb_y, 4.0, thumb_h),
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ResolvedCellColors {
    fg: RgbaColor,
    bg: RgbaColor,
    bold: bool,
    italic: bool,
    underline: UnderlineStyle,
    underline_color: RgbaColor,
    strike: bool,
    hidden: bool,
}

fn resolve_cell_visual(
    row: &Row,
    abs_line: usize,
    col: usize,
    base_bg: RgbaColor,
    params: &RenderParams<'_>,
) -> ResolvedCellColors {
    let cell = &row.cells[col];
    let theme = params.theme;
    let reverse_screen = params.screen.modes.reverse_screen;
    let bold = cell.style.attrs.contains(CellAttrs::BOLD);
    let italic = cell.style.attrs.contains(CellAttrs::ITALIC);
    let dim = cell.style.attrs.contains(CellAttrs::DIM);
    let reverse = cell.style.attrs.contains(CellAttrs::REVERSE) ^ reverse_screen;

    let mut fg = theme.resolve(cell.style.fg, bold && params.bold_is_bright, true);
    let mut bg = match cell.style.bg {
        terminal_core::cell::Color::DefaultBg if !reverse_screen => base_bg,
        other => theme.resolve(other, false, false),
    };

    if reverse {
        std::mem::swap(&mut fg, &mut bg);
    }
    if dim {
        fg = fg.dimmed();
    }

    if let Some(sel) = params.screen.selection {
        if sel.contains(abs_line, col) {
            bg = theme.selection_bg;
            fg = theme.selection_fg;
        }
    }

    for (idx, m) in params.search_matches.iter().enumerate() {
        if m.abs_line == abs_line && col >= m.start_col && col <= m.end_col {
            if Some(idx) == params.active_search_idx {
                bg = RgbaColor::rgb(0xF5, 0x9E, 0x0B);
                fg = RgbaColor::rgb(0x0B, 0x0F, 0x17);
            } else {
                bg = RgbaColor::rgba(0x06, 0xB6, 0xD4, 0x99);
                fg = RgbaColor::rgb(0xF8, 0xFA, 0xFC);
            }
            break;
        }
    }

    let underline = if cell.style.hyperlink_id != 0 && cell.style.underline == UnderlineStyle::None
    {
        UnderlineStyle::Single
    } else {
        cell.style.underline
    };
    let underline_color = cell
        .style
        .underline_color
        .map(|c| theme.resolve(c, false, true))
        .unwrap_or(fg);

    ResolvedCellColors {
        fg,
        bg,
        bold,
        italic,
        underline,
        underline_color,
        strike: cell.style.attrs.contains(CellAttrs::STRIKETHROUGH),
        hidden: cell.style.attrs.contains(CellAttrs::HIDDEN),
    }
}

fn build_row_render_node(
    pango_ctx: &pango::Context,
    cache: &mut RenderCache,
    row: &Row,
    abs_line: usize,
    base_bg: RgbaColor,
    params: &RenderParams<'_>,
) -> Option<gsk::RenderNode> {
    let cols = row.cells.len();
    if cols == 0 {
        return None;
    }

    let fonts = params.fonts;
    let cell_w = fonts.cell_width;
    let cell_h = fonts.cell_height;
    let row_snap = gtk4::Snapshot::new();

    let mut visuals = Vec::with_capacity(cols);
    for col in 0..cols {
        visuals.push(resolve_cell_visual(row, abs_line, col, base_bg, params));
    }

    // Pass 1: Batch contiguous background color rectangles.
    let mut col = 0usize;
    while col < cols {
        let bg = visuals[col].bg;
        if bg == base_bg {
            col += 1;
            continue;
        }
        let start = col;
        col += 1;
        while col < cols && visuals[col].bg == bg {
            col += 1;
        }
        let rx = (start as f32) * cell_w;
        let rw = ((col - start) as f32) * cell_w;
        row_snap.append_color(&to_gdk_rgba(bg), &graphene::Rect::new(rx, 0.0, rw, cell_h));
    }

    // Pass 2: Batch contiguous ASCII text runs, and place non-ASCII/wide graphemes at exact cell X!
    let mut col = 0usize;
    while col < cols {
        let cell = &row.cells[col];
        let vis = visuals[col];
        if cell.width == CellWidth::WideSpacer || vis.hidden || cell.grapheme.is_space() {
            col += 1;
            continue;
        }

        if let Grapheme::Single(ch) = cell.grapheme {
            if ch.is_ascii_graphic() {
                let start_col = col;
                let mut run_text = String::with_capacity(32);
                run_text.push(ch);
                col += 1;
                while col < cols {
                    let next_cell = &row.cells[col];
                    let next_vis = visuals[col];
                    if next_cell.width != CellWidth::Normal
                        || next_vis.hidden
                        || next_vis.fg != vis.fg
                        || next_vis.bold != vis.bold
                        || next_vis.italic != vis.italic
                    {
                        break;
                    }
                    match next_cell.grapheme {
                        Grapheme::Single(nc) if nc == ' ' || nc.is_ascii_graphic() => {
                            run_text.push(nc);
                            col += 1;
                        }
                        _ => break,
                    }
                }
                let trimmed = run_text.trim_end_matches(' ');
                if !trimmed.is_empty() {
                    let layout = pango::Layout::new(pango_ctx);
                    layout.set_font_description(Some(fonts.desc_for(vis.bold, vis.italic)));
                    layout.set_text(trimmed);
                    row_snap.save();
                    row_snap.translate(&graphene::Point::new((start_col as f32) * cell_w, 0.0));
                    row_snap.append_layout(&layout, &to_gdk_rgba(vis.fg));
                    row_snap.restore();
                }
                continue;
            }
        }

        // Non-ASCII / CJK / Emoji / Combining cluster: cached per-grapheme node pinned to exact column X.
        let mut scratch = [0u8; 4];
        let glyph_str = cell.grapheme.as_str_into(&mut scratch).to_string();
        let key = GlyphKey {
            text: glyph_str,
            rgba: vis.fg,
            bold: vis.bold,
            italic: vis.italic,
            style_epoch: cache.style_epoch,
        };
        let glyph_node = if let Some(existing) = cache.glyphs.get(&key) {
            Some(existing.clone())
        } else {
            let g_snap = gtk4::Snapshot::new();
            let layout = pango::Layout::new(pango_ctx);
            layout.set_font_description(Some(fonts.desc_for(vis.bold, vis.italic)));
            layout.set_text(&key.text);
            g_snap.append_layout(&layout, &to_gdk_rgba(vis.fg));
            let node = g_snap.to_node();
            if let Some(n) = &node {
                if cache.glyphs.len() >= MAX_GLYPH_CACHE_ENTRIES {
                    cache.glyphs.clear();
                }
                cache.glyphs.insert(key, n.clone());
            }
            node
        };

        if let Some(node) = glyph_node {
            row_snap.save();
            row_snap.translate(&graphene::Point::new((col as f32) * cell_w, 0.0));
            row_snap.append_node(&node);
            row_snap.restore();
        }
        col += 1;
    }

    // Pass 3: Underlines & strikethrough decorations.
    for (c_idx, vis) in visuals.iter().enumerate() {
        let x = (c_idx as f32) * cell_w;
        match vis.underline {
            UnderlineStyle::None => {}
            UnderlineStyle::Single => {
                row_snap.append_color(
                    &to_gdk_rgba(vis.underline_color),
                    &graphene::Rect::new(x, cell_h - 2.0, cell_w, 1.2),
                );
            }
            UnderlineStyle::Double => {
                let u_rgba = to_gdk_rgba(vis.underline_color);
                row_snap.append_color(&u_rgba, &graphene::Rect::new(x, cell_h - 3.0, cell_w, 1.0));
                row_snap.append_color(&u_rgba, &graphene::Rect::new(x, cell_h - 1.0, cell_w, 1.0));
            }
            UnderlineStyle::Curly => {
                let u_rgba = to_gdk_rgba(vis.underline_color);
                let half = (cell_w * 0.5).max(1.0);
                row_snap.append_color(&u_rgba, &graphene::Rect::new(x, cell_h - 2.5, half, 1.2));
                row_snap.append_color(
                    &u_rgba,
                    &graphene::Rect::new(x + half, cell_h - 1.3, cell_w - half, 1.2),
                );
            }
        }
        if vis.strike {
            row_snap.append_color(
                &to_gdk_rgba(vis.fg),
                &graphene::Rect::new(x, (cell_h * 0.52).floor(), cell_w, 1.2),
            );
        }
    }

    row_snap.to_node()
}

fn resolve_inline_image_texture(
    cache: &mut RenderCache,
    img: &InlineImage,
) -> Option<gdk::Texture> {
    if let Some(tex) = cache.images.get(&img.id) {
        return Some(tex.clone());
    }
    let tex = match img.format {
        InlineImageFormat::Png => {
            let loader = gdk_pixbuf::PixbufLoader::with_type("png").ok()?;
            loader.write(&img.data).ok()?;
            loader.close().ok()?;
            let pixbuf = loader.pixbuf()?;
            gdk::Texture::for_pixbuf(&pixbuf)
        }
        InlineImageFormat::Rgba { width, height } => {
            let stride = (width as usize).checked_mul(4)?;
            let needed = stride.checked_mul(height as usize)?;
            if width == 0 || height == 0 || img.data.len() < needed {
                return None;
            }
            let bytes = glib::Bytes::from(&img.data[..needed]);
            gdk::MemoryTexture::new(
                width as i32,
                height as i32,
                gdk::MemoryFormat::R8g8b8a8,
                &bytes,
                stride,
            )
            .upcast::<gdk::Texture>()
        }
        InlineImageFormat::Rgb { width, height } => {
            let stride = (width as usize).checked_mul(3)?;
            let needed = stride.checked_mul(height as usize)?;
            if width == 0 || height == 0 || img.data.len() < needed {
                return None;
            }
            let bytes = glib::Bytes::from(&img.data[..needed]);
            gdk::MemoryTexture::new(
                width as i32,
                height as i32,
                gdk::MemoryFormat::R8g8b8,
                &bytes,
                stride,
            )
            .upcast::<gdk::Texture>()
        }
    };
    if cache.images.len() >= 32 {
        cache.images.clear();
    }
    cache.images.insert(img.id, tex.clone());
    Some(tex)
}

fn to_gdk_rgba(c: RgbaColor) -> gdk::RGBA {
    let (r, g, b, a) = c.to_f32_rgba();
    gdk::RGBA::new(r, g, b, a)
}
