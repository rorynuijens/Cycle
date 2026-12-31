//! Fitness, fatigue and form over the last 90 days.

use adw::prelude::*;
use chrono::Datelike;
use std::cell::RefCell;
use std::f64::consts::TAU;
use std::rc::Rc;

use super::section;
use crate::training::fitness::PmcPoint;
use crate::ui::widgets::chart_text::{use_caption_font, write, Anchor};
use crate::ui::widgets::form_gauge::signed;

/// How far back the chart goes.
pub const DAYS: i64 = 90;
const HEIGHT: i32 = 198;

/// The vertical range, across all three series. Always holds zero, which form is drawn
/// against, and at least 10 points, so a little training does not fill the whole height.
fn plot_range(points: &[PmcPoint]) -> (f64, f64) {
    points
        .iter()
        .flat_map(|p| [p.ctl, p.atl, p.tsb])
        .fold((0.0, 10.0), |(min, max), v| (min.min(v), max.max(v)))
}

/// The three figures at the end of the chart, as it writes them.
fn end_labels(last: &PmcPoint) -> [String; 3] {
    [
        format!("Fitness {:.0}", last.ctl),
        format!("Form {}", signed(last.tsb)),
        format!("Fatigue {:.0}", last.atl),
    ]
}

/// Where to write labels that want to be at `wanted`, all of them `gap` apart and between
/// `top` and `bottom`: each as near its own line's end as the others allow.
fn spread(wanted: [f64; 3], gap: f64, (top, bottom): (f64, f64)) -> [f64; 3] {
    let mut order = [0, 1, 2];
    order.sort_by(|&a, &b| wanted[a].total_cmp(&wanted[b]));
    let mut at = wanted;
    let mut free = top;
    for &i in &order {
        at[i] = at[i].max(free);
        free = at[i] + gap;
    }
    let mut free = bottom;
    for &i in order.iter().rev() {
        at[i] = at[i].min(free);
        free = at[i] - gap;
    }
    at
}

/// The chart in words.
fn describe(points: &[PmcPoint]) -> String {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return "Fitness chart: nothing to show yet".into();
    };
    format!(
        "Fitness over the last {DAYS} days: from {:.0} to {:.0}. {}.",
        first.ctl,
        last.ctl,
        end_labels(last)[1..].join(". ")
    )
}

pub struct History {
    root: gtk::Box,
    synced: gtk::Label,
    chart: gtk::DrawingArea,
    points: Rc<RefCell<Vec<PmcPoint>>>,
}

impl History {
    pub fn new() -> Self {
        let (root, synced) = section("Fitness, Last 90 Days");
        root.set_tooltip_text(Some(
            "Fitness is your average training load over six weeks, fatigue over one week. \
             Form is fitness minus fatigue.",
        ));
        let points: Rc<RefCell<Vec<PmcPoint>>> = Rc::default();
        // `accent` makes `widget.color()` the accent colour, as in `sparkline.rs`.
        let chart = gtk::DrawingArea::builder()
            .content_height(HEIGHT)
            .hexpand(true)
            .css_classes(["accent"])
            .accessible_role(gtk::AccessibleRole::Img)
            .build();
        chart.set_draw_func({
            let points = Rc::clone(&points);
            move |widget, cr, w, h| draw(widget, cr, f64::from(w), f64::from(h), &points.borrow())
        });
        let content = super::card_content(0);
        content.append(&chart);
        root.append(&super::card(&content));
        Self {
            root,
            synced,
            chart,
            points,
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Replace the series. Two days are the least that make a line; before that the section
    /// is hidden. `synced` is how many of the activities behind it came from elsewhere.
    pub fn set(&self, points: Vec<PmcPoint>, synced: usize) {
        self.root.set_visible(points.len() >= 2);
        self.synced.set_label(&match synced {
            0 => String::new(),
            1 => "Includes 1 synced activity".into(),
            n => format!("Includes {n} synced activities"),
        });
        self.chart
            .update_property(&[gtk::accessible::Property::Label(&describe(&points))]);
        *self.points.borrow_mut() = points;
        self.chart.queue_draw();
    }
}

fn draw(widget: &gtk::DrawingArea, cr: &gtk::cairo::Context, w: f64, h: f64, points: &[PmcPoint]) {
    let (Some(last), true) = (points.last(), points.len() >= 2) else {
        return;
    };
    let accent = widget.color();
    let fg = widget.parent().map_or(accent, |p| p.color());
    let ink = |c: &gtk::gdk::RGBA, alpha: f64| {
        cr.set_source_rgba(c.red().into(), c.green().into(), c.blue().into(), alpha);
    };
    let text = use_caption_font(widget, cr);
    let labels = end_labels(last);
    let label_width = labels
        .iter()
        .filter_map(|l| cr.text_extents(l).ok())
        .map(|e| e.x_advance())
        .fold(0.0, f64::max);

    let (top, bottom) = (6.0, h - text * 1.8);
    let right = (w - label_width - 18.0).max(w * 0.5);
    let (low, high) = plot_range(points);
    let x_at = |i: usize| i as f64 / (points.len() - 1) as f64 * right;
    let y_at = |v: f64| bottom - (v - low) / (high - low) * (bottom - top);
    let line = |value: fn(&PmcPoint) -> f64| {
        cr.new_path();
        for (i, point) in points.iter().enumerate() {
            cr.line_to(x_at(i), y_at(value(point)));
        }
    };

    // Form, filled from zero.
    let zero = y_at(0.0);
    line(|p| p.tsb);
    cr.line_to(right, zero);
    cr.line_to(0.0, zero);
    cr.close_path();
    ink(&fg, 0.10);
    cr.fill().ok();
    ink(&fg, 0.35);
    cr.set_line_width(1.0);
    cr.move_to(0.0, zero);
    cr.line_to(right, zero);
    cr.stroke().ok();

    line(|p| p.atl);
    ink(&fg, 0.55);
    cr.set_line_width(1.5);
    cr.set_dash(&[4.0, 3.0], 0.0);
    cr.stroke().ok();
    cr.set_dash(&[], 0.0);

    line(|p| p.ctl);
    ink(&accent, 1.0);
    cr.set_line_width(2.5);
    cr.set_line_join(gtk::cairo::LineJoin::Round);
    cr.stroke().ok();
    cr.arc(right, y_at(last.ctl), 4.0, 0.0, TAU);
    cr.fill().ok();

    // Each figure beside the end of its own line, which is what says which line is which.
    let ends = [last.ctl, last.tsb, last.atl].map(|v| y_at(v) + text * 0.35);
    let at = spread(ends, text * 1.4, (top + text, bottom));
    for (i, label) in labels.iter().enumerate() {
        ink(&fg, if i == 0 { 1.0 } else { 0.7 });
        write(cr, label, right + 12.0, at[i], Anchor::Start);
    }

    // A tick and a name where each month begins, unless the name would run off the chart.
    ink(&fg, 0.7);
    cr.set_line_width(1.0);
    for (i, point) in points.iter().enumerate().filter(|(_, p)| p.date.day() == 1) {
        let x = x_at(i);
        if x + text * 2.5 > right {
            continue;
        }
        cr.move_to(x + 0.5, h - text);
        cr.line_to(x + 0.5, h);
        cr.stroke().ok();
        write(
            cr,
            &point.date.format("%b").to_string(),
            x + 6.0,
            h - 2.0,
            Anchor::Start,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn point(ctl: f64, atl: f64) -> PmcPoint {
        PmcPoint {
            date: NaiveDate::from_ymd_opt(2026, 8, 12).expect("hardcoded valid date"),
            ctl,
            atl,
            tsb: ctl - atl,
        }
    }

    #[test]
    fn should_always_show_zero_and_ten_points() {
        assert_eq!(plot_range(&[]), (0.0, 10.0));
        assert_eq!(plot_range(&[point(2.0, 3.0)]), (-1.0, 10.0));
        assert_eq!(plot_range(&[point(40.0, 75.0)]), (-35.0, 75.0));
    }

    #[test]
    fn should_write_each_label_at_its_lines_end_when_there_is_room() {
        let limits = (10.0, 100.0);
        assert_eq!(spread([50.0, 90.0, 20.0], 15.0, limits), [50.0, 90.0, 20.0]);
        // Too close: moved apart, in the order the lines end in.
        assert_eq!(spread([50.0, 52.0, 48.0], 15.0, limits), [63.0, 78.0, 48.0]);
        // Against the bottom and the top they stay on the chart.
        assert_eq!(
            spread([99.0, 100.0, 98.0], 15.0, limits),
            [85.0, 100.0, 70.0]
        );
        assert_eq!(spread([0.0, 1.0, 2.0], 15.0, limits), [10.0, 25.0, 40.0]);
    }

    #[test]
    fn should_say_in_words_where_fitness_went() {
        assert_eq!(
            describe(&[point(24.0, 20.0), point(11.0, 1.0)]),
            "Fitness over the last 90 days: from 24 to 11. Form +10. Fatigue 1."
        );
    }
}
