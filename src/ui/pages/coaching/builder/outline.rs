//! The outline: weeks against days, drawn from the rider's answers alone.

use adw::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

use super::words;
use crate::training::plan_outline::{OutlineDay, OutlineWeek, WeekKind};

const ROW_HEIGHT: i32 = 24;
/// Between two days, and between two weeks.
const GAP: i32 = 6;

pub(super) struct Outline {
    root: gtk::Grid,
    rows: RefCell<Vec<Row>>,
}

struct Row {
    number: gtk::Label,
    date: gtk::Label,
    days: gtk::DrawingArea,
    drawn: Rc<RefCell<Option<OutlineWeek>>>,
    kind: gtk::Label,
}

fn caption(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .css_classes(["caption", "dim-label"])
        .build()
}

impl Outline {
    pub fn new() -> Self {
        let root = gtk::Grid::builder()
            .column_spacing(12)
            .row_spacing(GAP)
            .build();
        let letters = gtk::Box::builder()
            .spacing(GAP)
            .homogeneous(true)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        for letter in ["M", "T", "W", "T", "F", "S", "S"] {
            let label = caption(letter);
            label.set_xalign(0.5);
            letters.append(&label);
        }
        root.attach(&letters, 1, 0, 1, 1);
        Self {
            root,
            rows: RefCell::new(Vec::new()),
        }
    }

    pub fn widget(&self) -> &gtk::Grid {
        &self.root
    }

    /// Show `weeks`, filling the rows already there.
    pub fn set(&self, weeks: &[OutlineWeek]) {
        let mut rows = self.rows.borrow_mut();
        while rows.len() > weeks.len() {
            self.root.remove_row(rows.len() as i32);
            rows.pop();
        }
        while rows.len() < weeks.len() {
            let row = Row::new();
            let at = rows.len() as i32 + 1;
            let name = gtk::Box::builder().spacing(6).build();
            name.append(&row.number);
            name.append(&row.date);
            self.root.attach(&name, 0, at, 1, 1);
            self.root.attach(&row.days, 1, at, 1, 1);
            self.root.attach(&row.kind, 2, at, 1, 1);
            rows.push(row);
        }
        for (row, week) in rows.iter().zip(weeks) {
            row.number.set_label(&format!("Week {}", week.number));
            row.date
                .set_label(&week.monday.format("%-d %b").to_string());
            row.kind.set_label(words::week_kind(week.kind));
            *row.drawn.borrow_mut() = Some(week.clone());
            let said = words::week_said(week);
            row.days
                .update_property(&[gtk::accessible::Property::Label(&said)]);
            row.days.queue_draw();
        }
    }
}

impl Row {
    fn new() -> Self {
        let number = gtk::Label::builder()
            .xalign(0.0)
            .css_classes(["caption"])
            .build();
        let drawn = Rc::new(RefCell::new(None));
        let days = gtk::DrawingArea::builder()
            .content_height(ROW_HEIGHT)
            .content_width(252)
            .hexpand(true)
            // The colour the rides are drawn in.
            .css_classes(["accent"])
            .accessible_role(gtk::AccessibleRole::Img)
            .build();
        days.set_draw_func({
            let drawn = Rc::clone(&drawn);
            move |area, cr, width, _| {
                if let Some(week) = drawn.borrow().as_ref() {
                    draw(area, cr, f64::from(width), week);
                }
            }
        });
        // Wide enough for the longest, so the days keep their place.
        let kind = caption("");
        kind.set_width_chars(8);
        Self {
            number,
            date: caption(""),
            days,
            drawn,
            kind,
        }
    }
}

/// How tall a ride is drawn: an easier week is lower.
fn ride_height(kind: WeekKind) -> f64 {
    match kind {
        WeekKind::Build | WeekKind::TimeOff => f64::from(ROW_HEIGHT),
        WeekKind::Taper | WeekKind::Event => 14.0,
        WeekKind::Recovery => 8.0,
    }
}

fn draw(area: &gtk::DrawingArea, cr: &gtk::cairo::Context, width: f64, week: &OutlineWeek) {
    let gap = f64::from(GAP);
    let tall = f64::from(ROW_HEIGHT);
    let wide = ((width - 6.0 * gap) / 7.0).max(0.0);
    let text = area.parent().map_or_else(|| area.color(), |p| p.color());
    let paint = |c: gtk::gdk::RGBA, alpha: f64| {
        cr.set_source_rgba(c.red().into(), c.green().into(), c.blue().into(), alpha);
    };
    for (i, day) in week.days.iter().enumerate() {
        let x = i as f64 * (wide + gap);
        match day {
            OutlineDay::Rest => {
                paint(text, 0.2);
                cr.rectangle(x, tall - 2.0, wide, 2.0);
            }
            OutlineDay::Ride => {
                let h = ride_height(week.kind);
                paint(area.color(), 1.0);
                rounded(cr, x, tall - h, wide, h, 6.0);
            }
            OutlineDay::Event => {
                paint(text, 1.0);
                rounded(cr, x, 0.0, wide, tall, tall / 2.0);
            }
            OutlineDay::Away => {
                cr.save().ok();
                rounded(cr, x, 0.0, wide, tall, 6.0);
                cr.clip();
                paint(text, 0.25);
                cr.set_line_width(3.0);
                let mut from = x - tall;
                while from < x + wide {
                    cr.move_to(from, tall);
                    cr.line_to(from + tall, 0.0);
                    from += 8.0;
                }
                cr.stroke().ok();
                cr.restore().ok();
                continue;
            }
        }
        cr.fill().ok();
    }
}

fn rounded(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, radius: f64) {
    use std::f64::consts::{FRAC_PI_2, PI};
    let r = radius.min(w / 2.0).min(h / 2.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, PI + FRAC_PI_2);
    cr.close_path();
}
