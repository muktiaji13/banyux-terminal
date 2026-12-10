use gtk4::gdk;

pub const BANYUX_CSS: &str = r#"
window.banyux-terminal-window {
    background-color: #0b0f17;
    color: #e2e8f0;
}

headerbar.banyux-header,
.banyux-header {
    background-image: none;
    background-color: #0f1623;
    color: #e2e8f0;
    border-bottom: 1px solid #1e293b;
    box-shadow: none;
    padding: 2px 6px;
    min-height: 36px;
}

headerbar.banyux-header label {
    color: #e2e8f0;
    font-weight: 600;
    font-size: 12px;
}

headerbar.banyux-header windowcontrols button {
    background-image: none;
    background-color: transparent;
    color: #cbd5e1;
}

headerbar.banyux-header windowcontrols button:hover {
    background-color: #1e293b;
    color: #f8fafc;
}

.banyux-brand-badge {
    background: linear-gradient(135deg, #1d4ed8, #0891b2);
    color: #f8fafc;
    font-weight: 700;
    font-size: 11px;
    letter-spacing: 0.6px;
    border-radius: 5px;
    padding: 3px 8px;
}

.banyux-tab-strip {
    background-color: #0d131f;
    border-bottom: 1px solid #1e293b;
    padding: 3px 6px;
    min-height: 32px;
}

.banyux-tab-pill {
    background-color: #131c2e;
    color: #94a3b8;
    border: 1px solid #1e293b;
    border-radius: 6px;
    padding: 2px 6px;
    margin-right: 4px;
}

.banyux-tab-pill.active-tab {
    background-color: #172542;
    color: #f8fafc;
    border-color: #2563eb;
    box-shadow: inset 0 -2px 0 #38bdf8;
}

.banyux-tab-btn {
    background: transparent;
    border: none;
    box-shadow: none;
    color: inherit;
    padding: 2px 6px;
    min-height: 22px;
    font-size: 12px;
    font-weight: 600;
}

.banyux-tab-close {
    background: transparent;
    border: none;
    box-shadow: none;
    color: #64748b;
    padding: 0 4px;
    min-height: 20px;
    min-width: 20px;
    border-radius: 4px;
}

.banyux-tab-close:hover {
    background-color: rgba(239, 68, 68, 0.22);
    color: #f87171;
}

button.banyux-icon-btn,
.banyux-icon-btn {
    background-image: none;
    background-color: #151f32;
    color: #e2e8f0;
    border: 1px solid #243452;
    box-shadow: none;
    border-radius: 6px;
    padding: 3px 9px;
    min-height: 24px;
    font-size: 12px;
}

button.banyux-icon-btn:hover,
.banyux-icon-btn:hover {
    background-image: none;
    background-color: #1e2d4a;
    border-color: #3b82f6;
    color: #f8fafc;
}

button.banyux-primary-btn,
.banyux-primary-btn {
    background-image: none;
    background-color: #2563eb;
    color: #f8fafc;
    border: 1px solid #3b82f6;
    box-shadow: none;
    border-radius: 6px;
    padding: 4px 12px;
    font-weight: 600;
}

button.banyux-primary-btn:hover,
.banyux-primary-btn:hover {
    background-image: none;
    background-color: #1d4ed8;
}

button.banyux-danger-btn,
.banyux-danger-btn {
    background-image: none;
    background-color: #b91c1c;
    color: #fef2f2;
    border: 1px solid #ef4444;
    box-shadow: none;
    border-radius: 6px;
    padding: 4px 12px;
    font-weight: 600;
}

.banyux-sidebar {
    background-color: #0e1522;
    border-right: 1px solid #1e293b;
    padding: 8px;
}

.banyux-section-title {
    color: #38bdf8;
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.8px;
}

button.banyux-profile-row,
.banyux-profile-row {
    background-image: none;
    background-color: #141e30;
    color: #e2e8f0;
    border: 1px solid #1e293b;
    box-shadow: none;
    border-radius: 6px;
    padding: 5px 8px;
    font-size: 12px;
}

.banyux-profile-row:hover {
    background-color: #1b2942;
    border-color: #3b82f6;
}

.banyux-pane-frame {
    border: 1px solid #162032;
    background-color: #0b0f17;
}

.banyux-pane-frame.focused-pane {
    border: 1px solid #2563eb;
}

.banyux-pane-bell {
    border: 1px solid #38bdf8;
}

.banyux-search-bar {
    background-color: #111928;
    border-bottom: 1px solid #2563eb;
    padding: 4px 8px;
}

.banyux-statusbar {
    background-color: #0d131f;
    border-top: 1px solid #1e293b;
    color: #94a3b8;
    font-size: 11px;
    padding: 2px 10px;
    min-height: 22px;
}

.banyux-status-accent {
    color: #38bdf8;
    font-weight: 600;
}

.banyux-dialog {
    background-color: #0f1623;
    color: #e2e8f0;
}

.banyux-code-preview {
    background-color: #090d14;
    color: #f8fafc;
    border: 1px solid #1e293b;
    border-radius: 6px;
    padding: 8px;
    font-family: monospace;
    font-size: 12px;
}

entry {
    background-color: #0b111d;
    color: #f1f5f9;
    border: 1px solid #273652;
    border-radius: 5px;
    padding: 3px 8px;
    min-height: 24px;
}

entry:focus {
    border-color: #3b82f6;
}

paned > separator {
    background-color: #1e293b;
    min-width: 3px;
    min-height: 3px;
}

paned > separator:hover {
    background-color: #3b82f6;
}

scrollbar slider {
    background-color: rgba(37, 99, 235, 0.72);
    border-radius: 999px;
    min-width: 6px;
    min-height: 6px;
}

scrollbar slider:hover {
    background-color: #3b82f6;
}

scrollbar slider:active {
    background-color: #60a5fa;
}
"#;

pub fn install_banyux_css() {
    let provider = gtk4::CssProvider::new();
    provider.load_from_data(BANYUX_CSS);
    if let Some(display) = gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}
