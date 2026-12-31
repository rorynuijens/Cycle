//! Training load per week, and how much work and time that was.

use adw::prelude::*;
use chrono::{Duration, NaiveDate};
use std::cell::RefCell;
use std::rc::Rc;

use super::section;
use crate::training::analytics::{week_start_of, VolumeTotals};
use crate::ui::widgets::chart_text::{use_caption_font, write, Anchor};

/// How many weeks the bars go back, this one included.
pub const WEEKS: i64 = 6;
const HEIGHT: i32 = 168;
/// The shortest bar, so an easy week still shows.
const MIN_BAR: f64 = 2.0;
/// The widest a bar gets, however wide the window.
const MAX_BAR: f64 = 48.0;

/// Names for `count` weeks, oldest first: the Monday each began, then "This week".
fn names(today: NaiveDate, count: usize) -> Vec<String> {
    let monday = week_start_of(today);
    (0..count)
        .rev()
        .map(|ago| match ago {
            0 => "This week".into(),
            n => (monday - Duration::weeks(n as i64))
                .format("%-d %b")
                .to_string(),
        })
        .collect()
}

/// A bar's height beside the hardest week's; `None` for a week without training.
fn bar_height(tss: f32, hardest: f32, room: f64) -> Option<f64> {
    (tss > 0.0).then(|| (f64::from(tss / hardest) * room).max(MIN_BAR))
}

fn describe(weeks: &[(String, f32)]) -> String {
    let list: Vec<String> = weeks
        .iter()
        .map(|(name, tss)| format!("{name} {tss:.0}"))
        .collect();
    format!("Training load per week, in TSS: {}.", list.join(", "))
}

/// Work and time this week and month, for under the bars.
fn volume_text(v: &VolumeTotals) -> String {
    format!(
        "This week: {:.1} h, {:.0} kJ\nThis month: {:.0} kJ",
        v.week_secs as f64 / 3600.0,
        v.week_kj,
        v.month_kj
    )
}

pub struct Weekly {
    root: gtk::Box,
    chart: gtk::DrawingArea,
    volume: gtk::Label,
    weeks: Rc<RefCell<Vec<(String, f32)>>>,
}

impl Weekly {
    pub fn new() -> Self {
        let (root, unit) = section("Weekly Load");
        unit.set_label("TSS");
        let weeks: Rc<RefCell<Vec<(String, f32)>>> = Rc::default();
        let chart = gtk::DrawingArea::builder()
            .content_height(HEIGHT)
            .hexpand(true)
            .vexpand(true)
            .css_classes(["accent"])
            .accessible_role(gtk::AccessibleRole::Img)
            .build();
        chart.set_draw_func({
            let weeks = Rc::clone(&weeks);
            move |widget, cr, w, h| draw(widget, cr, f64::from(w), f64::from(h), &weeks.borrow())
        });
        let volume = gtk::Label::builder()
            .xalign(0.0)
            .css_classes(["caption", "dim-label", "numeric"])
            .build();
        let content = super::card_content(12);
        content.append(&chart);
        content.append(&volume);
        root.append(&super::card(&content));
        Self {
            root,
            chart,
            volume,
            weeks,
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Replace the bars. `tss` runs oldest to newest and ends with the week of `today`.
    pub fn set(
        &self,
        tss: impl ExactSizeIterator<Item = f32>,
        volume: &VolumeTotals,
        today: NaiveDate,
    ) {
        let weeks: Vec<_> = names(today, tss.len()).into_iter().zip(tss).collect();
        self.chart
            .update_property(&[gtk::accessible::Property::Label(&describe(&weeks))]);
        *self.weeks.borrow_mut() = weeks;
        self.chart.queue_draw();
        self.volume.set_label(&volume_text(volume));
    }
}

fn draw(
    widget: &gtk::DrawingArea,
    cr: &gtk::cairo::Context,
    w: f64,
    h: f64,
    weeks: &[(String, f32)],
) {
    let accent = widget.color();
    let fg = widget.parent().map_or(accent, |p| p.color());
    let ink = |c: &gtk::gdk::RGBA, alpha: f64| {
        cr.set_source_rgba(c.red().into(), c.green().into(), c.blue().into(), alpha);
    };
    let text = use_caption_font(widget, cr);
    let hardest = weeks.iter().map(|(_, tss)| *tss).fold(0.0, f32::max);
    let slot = w / weeks.len().max(1) as f64;
    let bar = (slot - 12.0).clamp(1.0, MAX_BAR);
    let floor = h - text * 1.8;
    let room = floor - text * 1.6;

    for (i, (name, tss)) in weeks.iter().enumerate() {
        let middle = slot * (i as f64 + 0.5);
        let height = bar_height(*tss, hardest, room);
        match height {
            Some(height) => {
                ink(&accent, 1.0);
                cr.rectangle(middle - bar / 2.0, floor - height, bar, height);
            }
            // A week off keeps its place on the floor.
            None => {
                ink(&fg, 0.35);
                cr.rectangle(middle - bar / 2.0, floor - 1.0, bar, 1.0);
            }
        }
        cr.fill().ok();
        ink(&fg, 1.0);
        let above = floor - height.unwrap_or(1.0) - text * 0.5;
        write(cr, &format!("{tss:.0}"), middle, above, Anchor::Middle);
        ink(&fg, 0.7);
        // "This week" is wider than its bar in the smallest window: keep it on the chart.
        let half = cr.text_extents(name).map_or(0.0, |e| e.x_advance()) / 2.0;
        write(cr, name, middle.min(w - half), h - 2.0, Anchor::Middle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_name_each_week_by_its_monday_and_the_last_as_this_one() {
        // A Thursday, and the Monday and Sunday of the same week.
        for day in [28, 31] {
            let today = NaiveDate::from_ymd_opt(2026, 12, day).expect("hardcoded valid date");
            assert_eq!(names(today, 3), ["14 Dec", "21 Dec", "This week"]);
        }
        let sunday = NaiveDate::from_ymd_opt(2027, 1, 3).expect("hardcoded valid date");
        assert_eq!(names(sunday, 2), ["21 Dec", "This week"]);
    }

    #[test]
    fn should_measure_bars_against_the_hardest_week() {
        assert_eq!(bar_height(400.0, 400.0, 120.0), Some(120.0));
        assert_eq!(bar_height(200.0, 400.0, 120.0), Some(60.0));
        assert_eq!(bar_height(1.0, 400.0, 120.0), Some(MIN_BAR));
        assert_eq!(bar_height(0.0, 400.0, 120.0), None);
        assert_eq!(bar_height(0.0, 0.0, 120.0), None);
    }
}
