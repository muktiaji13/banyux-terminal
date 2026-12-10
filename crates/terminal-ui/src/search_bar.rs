use std::rc::Rc;

use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;

use terminal_core::search::SearchOptions;

pub type SearchQueryCallback =
    Rc<dyn Fn(String, SearchOptions) -> Result<(usize, Option<usize>), String>>;
pub type SearchStepCallback = Rc<dyn Fn(bool) -> (usize, Option<usize>)>;

pub struct SearchBarCallbacks {
    pub on_query_changed: SearchQueryCallback,
    pub on_step: SearchStepCallback,
    pub on_close: Rc<dyn Fn()>,
}

#[derive(Clone)]
pub struct SearchBarWidget {
    pub container: gtk4::Box,
    pub entry: gtk4::Entry,
    pub case_btn: gtk4::ToggleButton,
    pub regex_btn: gtk4::ToggleButton,
    pub status_lbl: gtk4::Label,
}

impl SearchBarWidget {
    pub fn build(callbacks: SearchBarCallbacks) -> Self {
        let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        bar.add_css_class("banyux-search-bar");
        bar.set_visible(false);

        let title = gtk4::Label::new(Some("Find:"));
        title.add_css_class("banyux-status-accent");
        bar.append(&title);

        let entry = gtk4::Entry::builder()
            .placeholder_text("Search scrollback & screen...")
            .width_chars(28)
            .build();
        bar.append(&entry);

        let case_btn = gtk4::ToggleButton::with_label("Aa");
        case_btn.set_tooltip_text(Some("Case Sensitive"));
        case_btn.add_css_class("banyux-icon-btn");
        bar.append(&case_btn);

        let regex_btn = gtk4::ToggleButton::with_label(".*");
        regex_btn.set_tooltip_text(Some("Regular Expression"));
        regex_btn.add_css_class("banyux-icon-btn");
        bar.append(&regex_btn);

        let prev_btn = gtk4::Button::with_label("Prev");
        prev_btn.add_css_class("banyux-icon-btn");
        bar.append(&prev_btn);

        let next_btn = gtk4::Button::with_label("Next");
        next_btn.add_css_class("banyux-icon-btn");
        bar.append(&next_btn);

        let status_lbl = gtk4::Label::new(Some("0 matches"));
        status_lbl.set_margin_start(6);
        status_lbl.set_hexpand(true);
        status_lbl.set_halign(gtk4::Align::Start);
        bar.append(&status_lbl);

        let close_btn = gtk4::Button::with_label("Close");
        close_btn.add_css_class("banyux-icon-btn");
        bar.append(&close_btn);

        let run_now = {
            let entry_c = entry.clone();
            let case_c = case_btn.clone();
            let regex_c = regex_btn.clone();
            let status_c = status_lbl.clone();
            let on_q = Rc::clone(&callbacks.on_query_changed);
            Rc::new(move || {
                let q = entry_c.text().to_string();
                if q.is_empty() {
                    let _ = on_q(String::new(), SearchOptions::default());
                    status_c.set_text("Type to search");
                    return;
                }
                let opts = SearchOptions {
                    case_sensitive: case_c.is_active(),
                    use_regex: regex_c.is_active(),
                };
                match on_q(q, opts) {
                    Ok((total, active)) => {
                        update_match_label(&status_c, total, active);
                    }
                    Err(err) => {
                        status_c.set_text(&err);
                    }
                }
            })
        };

        {
            let run = Rc::clone(&run_now);
            entry.connect_changed(move |_| {
                run();
            });
        }
        {
            let run = Rc::clone(&run_now);
            case_btn.connect_toggled(move |_| {
                run();
            });
        }
        {
            let run = Rc::clone(&run_now);
            regex_btn.connect_toggled(move |_| {
                run();
            });
        }
        {
            let on_step = Rc::clone(&callbacks.on_step);
            let status_c = status_lbl.clone();
            entry.connect_activate(move |_| {
                let (total, active) = on_step(true);
                update_match_label(&status_c, total, active);
            });
        }
        {
            let on_step = Rc::clone(&callbacks.on_step);
            let status_c = status_lbl.clone();
            prev_btn.connect_clicked(move |_| {
                let (total, active) = on_step(false);
                update_match_label(&status_c, total, active);
            });
        }
        {
            let on_step = Rc::clone(&callbacks.on_step);
            let status_c = status_lbl.clone();
            next_btn.connect_clicked(move |_| {
                let (total, active) = on_step(true);
                update_match_label(&status_c, total, active);
            });
        }
        {
            let bar_c = bar.clone();
            let on_close = Rc::clone(&callbacks.on_close);
            close_btn.connect_clicked(move |_| {
                bar_c.set_visible(false);
                on_close();
            });
        }
        {
            let key_ctrl = gtk4::EventControllerKey::new();
            let bar_c = bar.clone();
            let on_close = Rc::clone(&callbacks.on_close);
            key_ctrl.connect_key_pressed(move |_, keyval, _, _| {
                if keyval == gdk::Key::Escape {
                    bar_c.set_visible(false);
                    on_close();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
            entry.add_controller(key_ctrl);
        }

        Self {
            container: bar,
            entry,
            case_btn,
            regex_btn,
            status_lbl,
        }
    }

    pub fn open_and_focus(&self) {
        self.container.set_visible(true);
        self.entry.grab_focus();
        self.entry.select_region(0, -1);
    }
}

fn update_match_label(lbl: &gtk4::Label, total: usize, active: Option<usize>) {
    if total == 0 {
        lbl.set_text("0 matches");
    } else if let Some(idx) = active {
        lbl.set_text(&format!("{} / {} matches", idx + 1, total));
    } else {
        lbl.set_text(&format!("{total} matches"));
    }
}
