//! The most power held for each length of time, ever and lately.

use adw::prelude::*;
use std::cell::RefCell;
use std::f64::consts::TAU;
use std::rc::Rc;

use super::section;
use crate::ui::widgets::chart_text::{use_caption_font, write, Anchor};

/// Names for [`crate::training::analytics::CURVE_DURATIONS`], in the same order.
const DURATIONS: [&str; 10] = [
    "5 s", "10 s", "30 s", "1 min", "2 min", "5 min", "10 min", "20 min", "30 min", "1 h",
];
const HEIGHT: i32 = 186;

/// Best watts per duration: ever, and in the recent window. 0 is "never held".
type Curve = Vec<(u32, u32)>;

fn describe(curve: &Curve) -> String {
    let list: Vec<String> = DURATIONS
        .iter()
        .zip(curve)
        .filter(|(_, &(ever, _))| ever > 0)
        .map(|(name, &(ever, recent))| match recent {
            0 => format!("{name} {ever} watts"),
            _ => format!("{name} {ever} watts, {recent} lately"),
        })
        .collect();
    format!("Best power: {}.", list.join("; "))
}

pub struct BestPower {
    root: gtk::Box,
    chart: gtk::DrawingArea,
    curve: Rc<RefCell<Curve>>,
}

impl BestPower {
    pub fn new() -> Self {
        let (root, caption) = section("Best Power");
        caption.set_label("Watts");
        root.set_visible(false);
        let curve: Rc<RefCell<Curve>> = Rc::default();
        let chart = gtk::DrawingArea::builder()
            .content_height(HEIGHT)
            .hexpand(true)
            .css_classes(["accent"])
            .accessible_role(gtk::AccessibleRole::Img)
            .build();
        chart.set_draw_func({
            let curve = Rc::clone(&curve);
            move |widget, cr, w, h| draw(widget, cr, f64::from(w), f64::from(h), &curve.borrow())
        });
        let legend = gtk::Box::builder().spacing(18).build();
        for (text, recent) in [("Last 30 days", true), ("All time (watts shown)", false)] {
            let entry = gtk::Box::builder().spacing(6).build();
            entry.append(&sample(recent));
            entry.append(
                &gtk::Label::builder()
                    .label(text)
                    .css_classes(["caption", "dim-label"])
                    .build(),
            );
            legend.append(&entry);
        }
        let content = super::card_content(12);
        content.append(&chart);
        content.append(&legend);
        root.append(&super::card(&content));
        Self { root, chart, curve }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Replace both curves; hidden until a ride has power.
    pub fn set(&self, curve: Curve) {
        self.root
            .set_visible(curve.iter().any(|&(ever, _)| ever > 0));
        self.chart
            .update_property(&[gtk::accessible::Property::Label(&describe(&curve))]);
        *self.curve.borrow_mut() = curve;
        self.chart.queue_draw();
    }
}

/// A short piece of one of the two lines, for the legend.
fn sample(recent: bool) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(24)
        .content_height(12)
        .valign(gtk::Align::Center)
        .css_classes(if recent { ["accent"] } else { ["dim-label"] })
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    area.set_draw_func(move |widget, cr, w, h| {
        let c = widget.color();
        cr.set_source_rgba(
            c.red().into(),
            c.green().into(),
            c.blue().into(),
            c.alpha().into(),
        );
        if recent {
            cr.set_line_width(2.5);
        } else {
            cr.set_line_width(1.5);
            cr.set_dash(&[4.0, 3.0], 0.0);
        }
        cr.move_to(0.0, f64::from(h) / 2.0);
        cr.line_to(f64::from(w), f64::from(h) / 2.0);
        cr.stroke().ok();
    });
    area
}

fn draw(widget: &gtk::DrawingArea, cr: &gtk::cairo::Context, w: f64, h: f64, curve: &Curve) {
    let best = curve.iter().map(|&(ever, _)| ever).max().unwrap_or(0);
    if best == 0 {
        return;
    }
    let accent = widget.color();
    let fg = widget.parent().map_or(accent, |p| p.color());
    let ink = |c: &gtk::gdk::RGBA, alpha: f64| {
        cr.set_source_rgba(c.red().into(), c.green().into(), c.blue().into(), alpha);
    };
    let text = use_caption_font(widget, cr);
    let slot = w / curve.len() as f64;
    let (top, bottom) = (text * 1.8, h - text * 1.8);
    let x_at = |i: usize| slot * (i as f64 + 0.5);
    let y_at = |watts: u32| bottom - f64::from(watts) / f64::from(best) * (bottom - top);

    cr.set_line_width(1.0);
    for (i, name) in DURATIONS.iter().enumerate().take(curve.len()) {
        ink(&fg, 0.12);
        // From the curve down: above it stands the figure.
        cr.move_to(x_at(i), y_at(curve[i].0));
        cr.line_to(x_at(i), bottom);
        cr.stroke().ok();
        ink(&fg, 0.7);
        write(cr, name, x_at(i), h - 2.0, Anchor::Middle);
    }

    let held = |pick: fn(&(u32, u32)) -> u32| -> Vec<(f64, f64)> {
        curve
            .iter()
            .enumerate()
            .filter(|(_, both)| pick(both) > 0)
            .map(|(i, both)| (x_at(i), y_at(pick(both))))
            .collect()
    };
    let line = |points: &[(f64, f64)]| {
        cr.new_path();
        for &(x, y) in points {
            cr.line_to(x, y);
        }
        cr.stroke().ok();
    };
    ink(&fg, 0.6);
    cr.set_line_width(1.5);
    cr.set_dash(&[4.0, 3.0], 0.0);
    line(&held(|b| b.0));
    cr.set_dash(&[], 0.0);
    let recent = held(|b| b.1);
    ink(&accent, 1.0);
    cr.set_line_width(2.5);
    line(&recent);
    for (x, y) in recent {
        cr.arc(x, y, 4.0, 0.0, TAU);
        cr.fill().ok();
    }
    ink(&fg, 1.0);
    for (i, &(ever, _)) in curve.iter().enumerate().filter(|(_, b)| b.0 > 0) {
        write(
            cr,
            &ever.to_string(),
            x_at(i),
            y_at(ever) - text * 0.6,
            Anchor::Middle,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::training::analytics::CURVE_DURATIONS;

    #[test]
    fn should_name_every_duration() {
        assert_eq!(DURATIONS.len(), CURVE_DURATIONS.len());
    }

    #[test]
    fn should_leave_out_of_the_words_what_was_never_held() {
        assert_eq!(
            describe(&vec![(720, 610), (650, 0), (0, 0)]),
            "Best power: 5 s 720 watts, 610 lately; 10 s 650 watts."
        );
    }
}
