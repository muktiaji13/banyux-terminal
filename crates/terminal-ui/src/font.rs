use gtk4::pango;

#[derive(Debug, Clone)]
pub struct FontSet {
    pub family: String,
    pub size_pt: f64,
    pub line_spacing: f64,
    pub regular: pango::FontDescription,
    pub bold: pango::FontDescription,
    pub italic: pango::FontDescription,
    pub bold_italic: pango::FontDescription,
    pub cell_width: f32,
    pub cell_height: f32,
}

impl FontSet {
    pub fn build(
        pango_ctx: &pango::Context,
        family: &str,
        size_pt: f64,
        line_spacing: f64,
    ) -> Self {
        let clamped_pt = size_pt.clamp(6.0, 36.0);
        let clamped_spacing = line_spacing.clamp(0.9, 1.8);
        let clean_family = if family.trim().is_empty() {
            "Monospace"
        } else {
            family.trim()
        };

        let mut regular = pango::FontDescription::new();
        regular.set_family(clean_family);
        regular.set_size((clamped_pt * f64::from(pango::SCALE)).round() as i32);
        regular.set_weight(pango::Weight::Normal);
        regular.set_style(pango::Style::Normal);

        let mut bold = regular.clone();
        bold.set_weight(pango::Weight::Bold);

        let mut italic = regular.clone();
        italic.set_style(pango::Style::Italic);

        let mut bold_italic = regular.clone();
        bold_italic.set_weight(pango::Weight::Bold);
        bold_italic.set_style(pango::Style::Italic);

        let probe = pango::Layout::new(pango_ctx);
        probe.set_font_description(Some(&regular));
        probe.set_text("MMMMMMMMMM");
        let (ten_w, raw_h) = probe.pixel_size();

        let cell_width = if ten_w > 0 {
            (ten_w as f32 / 10.0).max(5.0)
        } else {
            8.0
        };
        let base_h = (raw_h as f32).max(10.0);
        let cell_height = (base_h * clamped_spacing as f32).ceil().max(10.0);

        Self {
            family: clean_family.to_string(),
            size_pt: clamped_pt,
            line_spacing: clamped_spacing,
            regular,
            bold,
            italic,
            bold_italic,
            cell_width,
            cell_height,
        }
    }

    pub fn desc_for(&self, is_bold: bool, is_italic: bool) -> &pango::FontDescription {
        match (is_bold, is_italic) {
            (false, false) => &self.regular,
            (true, false) => &self.bold,
            (false, true) => &self.italic,
            (true, true) => &self.bold_italic,
        }
    }

    pub fn grid_dimensions_for_pixels(
        &self,
        width_px: i32,
        height_px: i32,
        pad_px: f32,
    ) -> (usize, usize) {
        let usable_w = (width_px as f32 - pad_px * 2.0).max(self.cell_width * 2.0);
        let usable_h = (height_px as f32 - pad_px * 2.0).max(self.cell_height);
        let cols = (usable_w / self.cell_width).floor() as usize;
        let rows = (usable_h / self.cell_height).floor() as usize;
        (cols.clamp(2, 500), rows.clamp(1, 300))
    }
}
