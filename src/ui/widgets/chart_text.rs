//! Small text inside a Cairo drawing.
//!
//! Drawn in the widget's own font at the size of a `caption`, so a number beside a chart
//! grows with the desktop's text size like the labels around it.

use adw::prelude::*;

/// Size of the `caption` style beside body text.
const CAPTION_SCALE: f64 = 0.82;

/// Where the given x lies in the text.
#[derive(Clone, Copy)]
pub enum Anchor {
    Start,
    Middle,
    End,
}

/// Choose the caption font for what is written next. Returns its size in pixels.
pub fn use_caption_font(widget: &impl IsA<gtk::Widget>, cr: &gtk::cairo::Context) -> f64 {
    use gtk::cairo::{FontSlant, FontWeight};
    let font = widget.pango_context().font_description();
    let family = font.as_ref().and_then(|f| f.family());
    cr.select_font_face(
        family.as_deref().unwrap_or("Sans"),
        FontSlant::Normal,
        FontWeight::Normal,
    );
    let size = font.filter(|f| f.size() > 0).map_or(14.0, |f| {
        let units = f64::from(f.size()) / f64::from(gtk::pango::SCALE);
        // In points unless it says otherwise.
        if f.is_size_absolute() {
            units
        } else {
            units * text_dpi() / 72.0
        }
    }) * CAPTION_SCALE;
    cr.set_font_size(size);
    size
}

/// Dots per inch, which carries the desktop's text scaling.
fn text_dpi() -> f64 {
    gtk::Settings::default()
        .map(|s| f64::from(s.gtk_xft_dpi()) / 1024.0)
        .filter(|dpi| *dpi > 0.0)
        .unwrap_or(96.0)
}

/// Write `text` with its baseline at `y`.
pub fn write(cr: &gtk::cairo::Context, text: &str, x: f64, y: f64, anchor: Anchor) {
    let width = cr.text_extents(text).map_or(0.0, |e| e.x_advance());
    let x = match anchor {
        Anchor::Start => x,
        Anchor::Middle => x - width / 2.0,
        Anchor::End => x - width,
    };
    cr.move_to(x, y);
    cr.show_text(text).ok();
}
