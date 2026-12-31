//! Form as a half-circle dial: where the rider is now, and where a session leaves them.
//!
//! The bands are [`TsbBand`]'s own. A line marks form now and an accent dot marks tonight, so
//! picking another session moves the dot and nothing else.

// The Dashboard shows it from step 5 of docs/DASHBOARD_PLAN.md, and this line goes then.
#![allow(dead_code)]

use adw::prelude::*;
use std::cell::Cell;
use std::f64::consts::{PI, TAU};
use std::rc::Rc;

use super::chart_text::{use_caption_font, write, Anchor};
use crate::training::fitness::TsbBand;

/// The dial runs from minus this to plus this; form beyond it sits at the end.
const REACH: f64 = 40.0;
/// The narrowest dial with room inside for a signed two-digit number. It leaves nearly half
/// the card for the words beside it in the smallest window.
const MIN_WIDTH: i32 = 330;
const HEIGHT: i32 = 204;
/// The ring's thickness, as a share of its outer radius.
const THICKNESS: f64 = 0.20;
/// Room under the dial's centre line for the last line of text.
const BELOW: f64 = 12.0;

/// How far round the dial `form` lies: 0 at the left end, 1 at the right.
fn share(form: f64) -> f64 {
    ((form + REACH) / (2.0 * REACH)).clamp(0.0, 1.0)
}

/// A Form value as the app writes it: signed and whole, with a real minus, and a plain 0.
pub fn signed(form: f64) -> String {
    match form.round() as i64 {
        0 => "0".to_string(),
        n if n < 0 => format!("−{}", n.unsigned_abs()),
        n => format!("+{n}"),
    }
}

/// What the dial says, in words.
fn describe(now: Option<f64>, tonight: Option<f64>) -> String {
    let Some(now) = now else {
        return "Form gauge: no rides to work form out from yet".to_string();
    };
    let mut text = format!("Form now {}, {}.", signed(now), TsbBand::of(now).name());
    if let Some(tonight) = tonight {
        text.push_str(&format!(
            " Tonight, after the chosen session: {}, {}.",
            signed(tonight),
            TsbBand::of(tonight).name()
        ));
    }
    text
}

#[derive(Clone, Copy, Default)]
struct Reading {
    now: Option<f64>,
    tonight: Option<f64>,
}

pub struct FormGauge {
    root: gtk::Overlay,
    area: gtk::DrawingArea,
    number: gtk::Label,
    band: gtk::Label,
    caption: gtk::Label,
    reading: Rc<Cell<Reading>>,
}

impl FormGauge {
    pub fn new() -> Self {
        let reading = Rc::new(Cell::new(Reading::default()));
        // `accent` makes `widget.color()` the accent colour, as in `sparkline.rs`.
        let area = gtk::DrawingArea::builder()
            .content_width(MIN_WIDTH)
            .content_height(HEIGHT)
            .hexpand(true)
            .css_classes(["accent"])
            .accessible_role(gtk::AccessibleRole::Img)
            .build();
        area.set_draw_func({
            let reading = Rc::clone(&reading);
            move |widget, cr, width, height| {
                draw(
                    widget,
                    cr,
                    f64::from(width),
                    f64::from(height),
                    reading.get(),
                );
            }
        });

        let label = |classes: &[&str]| gtk::Label::builder().css_classes(classes).build();
        let number = label(&["display", "numeric"]);
        let band = label(&["title-4"]);
        let caption = label(&["caption", "dim-label"]);
        let middle = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::End)
            .can_target(false)
            .build();
        middle.append(&number);
        middle.append(&band);
        middle.append(&caption);

        let root = gtk::Overlay::builder().child(&area).build();
        root.add_overlay(&middle);

        let gauge = Self {
            root,
            area,
            number,
            band,
            caption,
            reading,
        };
        gauge.set(None, None);
        gauge
    }

    pub fn widget(&self) -> &gtk::Overlay {
        &self.root
    }

    /// Show form as it is, and as the chosen session leaves it. `now` is `None` before the
    /// first ride, `tonight` when there is nothing left to choose today.
    pub fn set(&self, now: Option<f64>, tonight: Option<f64>) {
        let tonight = tonight.filter(|_| now.is_some());
        self.reading.set(Reading { now, tonight });
        match now {
            Some(form) => {
                self.number.set_label(&signed(form));
                self.band.set_label(TsbBand::of(form).name());
                self.caption.set_label("Form now");
            }
            None => {
                self.number.set_label("—");
                self.band.set_label("No form yet");
                self.caption.set_label("It starts with your first ride");
            }
        }
        self.area
            .update_property(&[gtk::accessible::Property::Label(&describe(now, tonight))]);
        self.area.queue_draw();
    }
}

fn draw(widget: &gtk::DrawingArea, cr: &gtk::cairo::Context, w: f64, h: f64, reading: Reading) {
    let accent = widget.color();
    let fg = widget.parent().map_or(accent, |p| p.color());
    let ink = |c: &gtk::gdk::RGBA, alpha: f64| {
        cr.set_source_rgba(c.red().into(), c.green().into(), c.blue().into(), alpha);
    };

    let text = use_caption_font(widget, cr);
    let (cx, cy) = (w / 2.0, h - BELOW);
    // The edge numbers stand outside the ring: above it, and to either side.
    let outer = (cx - text * 2.4).min(cy - text * 1.6).max(1.0);
    let inner = outer * (1.0 - THICKNESS);
    let angle = |form: f64| PI + share(form) * PI;
    let at = |form: f64, r: f64| (cx + r * angle(form).cos(), cy + r * angle(form).sin());

    let mut from = -REACH;
    for (i, band) in TsbBand::ALL.into_iter().enumerate() {
        let to = TsbBand::EDGES.get(i).copied().unwrap_or(REACH);
        // Fresh is where hard work pays, so it alone is tinted.
        match band {
            TsbBand::Fresh => ink(&accent, 0.25),
            _ if i % 2 == 0 => ink(&fg, 0.18),
            _ => ink(&fg, 0.10),
        }
        // A gap of two pixels, the same at both radii.
        let gap = |r: f64| 1.0 / r;
        cr.new_path();
        cr.arc(
            cx,
            cy,
            outer,
            angle(from) + gap(outer),
            angle(to) - gap(outer),
        );
        cr.arc_negative(
            cx,
            cy,
            inner,
            angle(to) - gap(inner),
            angle(from) + gap(inner),
        );
        cr.close_path();
        cr.fill().ok();
        from = to;
    }

    ink(&fg, 0.75);
    for edge in TsbBand::EDGES {
        let (x, y) = at(edge, outer + text * 0.6);
        let anchor = if edge < 0.0 {
            Anchor::End
        } else {
            Anchor::Start
        };
        write(cr, &signed(edge), x, y, anchor);
    }

    let Some(now) = reading.now else {
        return;
    };
    ink(&fg, 1.0);
    cr.set_line_width(4.0);
    cr.set_line_cap(gtk::cairo::LineCap::Round);
    let (x, y) = at(now, inner - 6.0);
    cr.move_to(x, y);
    let (x, y) = at(now, outer + 4.0);
    cr.line_to(x, y);
    cr.stroke().ok();

    if let Some(tonight) = reading.tonight {
        let (x, y) = at(tonight, (outer + inner) / 2.0);
        let radius = (outer - inner) * 0.32;
        // Cut a rim out of what lies beneath, so the card shows through in either theme.
        cr.set_operator(gtk::cairo::Operator::Clear);
        cr.arc(x, y, radius + 3.0, 0.0, TAU);
        cr.fill().ok();
        cr.set_operator(gtk::cairo::Operator::Over);
        ink(&accent, 1.0);
        cr.arc(x, y, radius, 0.0, TAU);
        cr.fill().ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_place_form_along_the_dial_and_stop_at_its_ends() {
        assert_eq!(share(-40.0), 0.0);
        assert_eq!(share(0.0), 0.5);
        assert_eq!(share(20.0), 0.75);
        assert_eq!(share(40.0), 1.0);
        assert_eq!((share(-90.0), share(90.0)), (0.0, 1.0));
    }

    #[test]
    fn should_have_room_on_the_dial_for_every_band() {
        let ends = [&[-REACH][..], &TsbBand::EDGES, &[REACH]].concat();
        assert!(ends.windows(2).all(|w| w[0] < w[1]), "{ends:?}");
    }

    #[test]
    fn should_write_form_signed_and_never_as_minus_zero() {
        assert_eq!(signed(10.4), "+10");
        assert_eq!(signed(-12.6), "−13");
        assert_eq!(signed(-0.4), "0");
        assert_eq!(signed(0.4), "0");
    }

    #[test]
    fn should_say_in_words_what_the_dial_shows() {
        assert_eq!(
            describe(Some(10.0), Some(-12.0)),
            "Form now +10, Fresh. Tonight, after the chosen session: −12, Tired."
        );
        assert_eq!(describe(Some(-31.0), None), "Form now −31, Rest first.");
        assert!(describe(None, None).contains("no rides"));
    }
}
