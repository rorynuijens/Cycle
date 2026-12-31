//! HRV, resting heart rate and sleep score, each beside the rider's own average.
//!
//! The grey band is the coach's own limit ([`ADVERSE_DEVIATION_PCT`]), so a dot outside it is
//! exactly what the morning brief was told about.

// The Dashboard shows it from step 5 of docs/DASHBOARD_PLAN.md, and this line goes then.
#![allow(dead_code)]

use adw::prelude::*;
use std::cell::Cell;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::rc::Rc;

use super::chart_text::{use_caption_font, write, Anchor};
use crate::training::analytics::{RecoverySignal, SignalReading, ADVERSE_DEVIATION_PCT};

/// How far from the average the bar reaches, in percent. A reading beyond it sits at the end.
const REACH_PCT: f32 = 15.0;
const BAR_WIDTH: i32 = 144;
const BAR_HEIGHT: i32 = 42;

/// Name and unit, in [`crate::training::analytics::recovery_signals`]' order.
const SIGNALS: [(&str, &str); 3] = [
    ("HRV", "ms"),
    ("Resting heart rate", "bpm"),
    ("Sleep score", ""),
];

/// How far along the bar a deviation lies: 0 at the left end, 1 at the right.
fn share(deviation_pct: f32) -> f64 {
    f64::from((deviation_pct / REACH_PCT + 1.0) / 2.0).clamp(0.0, 1.0)
}

/// The two ends of the grey band, in the signal's own unit.
fn band(baseline: f32) -> (f32, f32) {
    let off = baseline * ADVERSE_DEVIATION_PCT / 100.0;
    (baseline - off, baseline + off)
}

/// The words beside the bar.
fn verdict(signal: &RecoverySignal) -> String {
    match (&signal.reading, signal.latest) {
        (Some(r), _) if r.deviation_pct.abs() < ADVERSE_DEVIATION_PCT => "Near average".into(),
        (Some(r), _) => {
            let side = if r.deviation_pct > 0.0 {
                "above"
            } else {
                "below"
            };
            format!("{:.0}% {side} average", r.deviation_pct.abs())
        }
        (None, Some(_)) => "Too few days to average".into(),
        (None, None) => "No reading today".into(),
    }
}

/// The row in words, for the bar's accessible label.
fn describe(name: &str, unit: &str, signal: &RecoverySignal) -> String {
    let mut text = name.to_string();
    if let Some(latest) = signal.latest {
        text.push_str(&format!(" {latest:.0}"));
        if !unit.is_empty() {
            text.push_str(&format!(" {unit}"));
        }
    }
    text.push_str(&format!(". {}.", verdict(signal)));
    if let Some(r) = &signal.reading {
        let (low, high) = band(r.baseline);
        text.push_str(&format!(
            " Within {ADVERSE_DEVIATION_PCT:.0}% of average: {low:.0} to {high:.0}."
        ));
    }
    text
}

/// What a bar draws: the average and how far off it the reading is.
#[derive(Clone, Copy)]
struct Bar {
    baseline: f32,
    deviation_pct: f32,
}

impl From<&SignalReading> for Bar {
    fn from(r: &SignalReading) -> Self {
        Self {
            baseline: r.baseline,
            deviation_pct: r.deviation_pct,
        }
    }
}

struct Row {
    name: &'static str,
    unit: &'static str,
    value: gtk::Label,
    unit_label: gtk::Label,
    area: gtk::DrawingArea,
    words: gtk::Label,
    bar: Rc<Cell<Option<Bar>>>,
}

pub struct RecoveryCheck {
    list: gtk::ListBox,
    rows: [Row; 3],
}

impl RecoveryCheck {
    pub fn new() -> Self {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        // One width for each column, so the three bars start and end together.
        let columns = [0; 3].map(|_| gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal));
        let rows = SIGNALS.map(|(name, unit)| Row::new(name, unit, &list, &columns));
        Self { list, rows }
    }

    pub fn widget(&self) -> &gtk::ListBox {
        &self.list
    }

    pub fn set(&self, signals: &[RecoverySignal; 3]) {
        for (row, signal) in self.rows.iter().zip(signals) {
            row.set(signal);
        }
    }
}

impl Row {
    fn new(
        name: &'static str,
        unit: &'static str,
        list: &gtk::ListBox,
        columns: &[gtk::SizeGroup; 3],
    ) -> Self {
        let bar = Rc::new(Cell::new(None));
        let name_label = gtk::Label::builder().label(name).xalign(0.0).build();
        let value = gtk::Label::builder()
            .css_classes(["title-4", "numeric"])
            .build();
        let unit_label = gtk::Label::builder()
            .label(unit)
            .css_classes(["caption", "dim-label"])
            .build();
        let reading = gtk::Box::builder()
            .spacing(6)
            .valign(gtk::Align::Center)
            .build();
        reading.append(&value);
        reading.append(&unit_label);

        // `accent` makes `widget.color()` the accent colour, as in `sparkline.rs`.
        let area = gtk::DrawingArea::builder()
            .content_width(BAR_WIDTH)
            .content_height(BAR_HEIGHT)
            .hexpand(true)
            .css_classes(["accent"])
            .accessible_role(gtk::AccessibleRole::Img)
            .build();
        area.set_draw_func({
            let bar = Rc::clone(&bar);
            move |widget, cr, width, height| {
                draw(widget, cr, f64::from(width), f64::from(height), bar.get());
            }
        });
        let words = gtk::Label::builder()
            .xalign(0.0)
            .css_classes(["caption"])
            .build();

        let content = gtk::Box::builder()
            .spacing(18)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(18)
            .margin_end(18)
            .build();
        content.append(&name_label);
        content.append(&reading);
        content.append(&area);
        content.append(&words);
        columns[0].add_widget(&name_label);
        columns[1].add_widget(&reading);
        columns[2].add_widget(&words);
        list.append(
            &gtk::ListBoxRow::builder()
                .child(&content)
                .activatable(false)
                .focusable(false)
                .build(),
        );
        Self {
            name,
            unit,
            value,
            unit_label,
            area,
            words,
            bar,
        }
    }

    fn set(&self, signal: &RecoverySignal) {
        self.bar.set(signal.reading.as_ref().map(Bar::from));
        match signal.latest {
            Some(latest) => self.value.set_label(&format!("{latest:.0}")),
            None => self.value.set_label("—"),
        }
        self.unit_label
            .set_visible(signal.latest.is_some() && !self.unit.is_empty());
        self.words.set_label(&verdict(signal));
        let adverse = signal
            .reading
            .as_ref()
            .is_some_and(|r| r.is_adverse(ADVERSE_DEVIATION_PCT));
        let (on, off) = if adverse {
            ("warning", "dim-label")
        } else {
            ("dim-label", "warning")
        };
        self.words.remove_css_class(off);
        self.words.add_css_class(on);
        self.area
            .update_property(&[gtk::accessible::Property::Label(&describe(
                self.name, self.unit, signal,
            ))]);
        self.area.queue_draw();
    }
}

/// A bar with round ends.
fn pill(cr: &gtk::cairo::Context, x0: f64, x1: f64, y: f64, height: f64) {
    let r = height / 2.0;
    cr.new_path();
    cr.arc(x0 + r, y, r, FRAC_PI_2, PI + FRAC_PI_2);
    cr.arc(x1 - r, y, r, -FRAC_PI_2, FRAC_PI_2);
    cr.close_path();
    cr.fill().ok();
}

fn draw(widget: &gtk::DrawingArea, cr: &gtk::cairo::Context, w: f64, h: f64, bar: Option<Bar>) {
    let accent = widget.color();
    let fg = widget.parent().map_or(accent, |p| p.color());
    let ink = |c: &gtk::gdk::RGBA, alpha: f64| {
        cr.set_source_rgba(c.red().into(), c.green().into(), c.blue().into(), alpha);
    };
    const DOT: f64 = 7.0;
    let y = h * 0.36;
    // The dot's middle runs from end to end, so it stays inside the drawing at both.
    let x_at = |share: f64| DOT + 3.0 + share * (w - 2.0 * (DOT + 3.0));

    ink(&fg, 0.10);
    pill(cr, 0.0, w, y, 6.0);
    // With nothing to compare there is a track, and no band or dot to misread.
    let Some(bar) = bar else {
        return;
    };
    let (left, right) = (
        x_at(share(-ADVERSE_DEVIATION_PCT)),
        x_at(share(ADVERSE_DEVIATION_PCT)),
    );
    ink(&fg, 0.20);
    pill(cr, left, right, y, 12.0);

    use_caption_font(widget, cr);
    ink(&fg, 0.75);
    let (low, high) = band(bar.baseline);
    write(cr, &format!("{low:.0}"), left, h - 3.0, Anchor::Middle);
    write(cr, &format!("{high:.0}"), right, h - 3.0, Anchor::Middle);

    let x = x_at(share(bar.deviation_pct));
    cr.set_operator(gtk::cairo::Operator::Clear);
    cr.arc(x, y, DOT + 2.0, 0.0, TAU);
    cr.fill().ok();
    cr.set_operator(gtk::cairo::Operator::Over);
    ink(&accent, 1.0);
    cr.arc(x, y, DOT, 0.0, TAU);
    cr.fill().ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signal(latest: f32, baseline: f32, higher_is_worse: bool) -> RecoverySignal {
        RecoverySignal {
            latest: Some(latest),
            reading: Some(SignalReading {
                label: "x",
                latest,
                baseline,
                deviation_pct: (latest - baseline) / baseline * 100.0,
                higher_is_worse,
            }),
        }
    }

    #[test]
    fn should_place_a_reading_along_the_bar_and_stop_at_its_ends() {
        assert_eq!(share(0.0), 0.5);
        assert_eq!((share(-15.0), share(15.0)), (0.0, 1.0));
        assert_eq!((share(-60.0), share(60.0)), (0.0, 1.0));
        assert!((share(5.0) - 2.0 / 3.0).abs() < 1e-6);
    }

    /// The words and the band turn at the same reading as the coach's own limit.
    #[test]
    fn should_leave_the_average_at_exactly_five_percent() {
        assert_eq!(verdict(&signal(95.1, 100.0, false)), "Near average");
        assert_eq!(verdict(&signal(95.0, 100.0, false)), "5% below average");
        assert_eq!(verdict(&signal(104.9, 100.0, true)), "Near average");
        assert_eq!(verdict(&signal(105.0, 100.0, true)), "5% above average");
        assert_eq!(band(100.0), (95.0, 105.0));
    }

    #[test]
    fn should_say_why_there_is_nothing_to_compare() {
        let none = RecoverySignal {
            latest: None,
            reading: None,
        };
        assert_eq!(verdict(&none), "No reading today");
        assert_eq!(describe("HRV", "ms", &none), "HRV. No reading today.");
        let early = RecoverySignal {
            latest: Some(38.0),
            reading: None,
        };
        assert_eq!(
            describe("HRV", "ms", &early),
            "HRV 38 ms. Too few days to average."
        );
    }

    #[test]
    fn should_say_in_words_what_the_bar_shows() {
        assert_eq!(
            describe("Resting heart rate", "bpm", &signal(66.0, 60.0, true)),
            "Resting heart rate 66 bpm. 10% above average. Within 5% of average: 57 to 63."
        );
        assert_eq!(
            describe("Sleep score", "", &signal(80.0, 80.0, false)),
            "Sleep score 80. Near average. Within 5% of average: 76 to 84."
        );
    }

    /// Both readiness widgets on cards, in both themes and at a narrow and a wide size.
    #[test]
    #[ignore = "a tool for reviewing UI, not an assertion"]
    fn readiness_screenshots() {
        use crate::ui::pages::calendar::screenshots::{shoot, start, theme};
        use crate::ui::widgets::form_gauge::FormGauge;
        start();
        let none = RecoverySignal {
            latest: None,
            reading: None,
        };
        let early = RecoverySignal {
            latest: Some(74.0),
            reading: None,
        };
        let usual = [
            signal(38.0, 38.0, false),
            signal(53.0, 53.6, true),
            signal(75.0, 77.0, false),
        ];
        let off = [
            signal(30.0, 38.0, false),
            signal(57.0, 53.0, true),
            signal(86.0, 77.0, false),
        ];
        let missing = [signal(38.0, 38.0, false), none, early];
        let cases = [
            ("usual", Some(10.0), Some(5.0), &usual),
            ("off", Some(-34.0), Some(-60.0), &off),
            ("rest", Some(-8.0), Some(-8.0), &missing),
            ("none", None, None, &missing),
        ];
        for dark in [false, true] {
            theme(dark);
            for (width, size) in [(720, "narrow"), (900, "wide")] {
                let page = gtk::Box::builder()
                    .orientation(gtk::Orientation::Vertical)
                    .spacing(24)
                    .margin_top(24)
                    .margin_bottom(24)
                    .margin_start(24)
                    .margin_end(24)
                    .build();
                for pair in cases.chunks(2) {
                    let gauges = gtk::Box::builder().spacing(12).homogeneous(true).build();
                    for (_, now, tonight, _) in pair {
                        let gauge = FormGauge::new();
                        gauge.set(*now, *tonight);
                        let card = gtk::Box::builder().css_classes(["card"]).build();
                        gauge.widget().set_margin_top(12);
                        gauge.widget().set_margin_bottom(12);
                        card.append(gauge.widget());
                        gauges.append(&card);
                    }
                    page.append(&gauges);
                }
                for (_, _, _, signals) in &cases[..3] {
                    let check = RecoveryCheck::new();
                    check.set(signals);
                    page.append(check.widget());
                }
                let window = adw::Window::builder().content(&page).build();
                let mode = if dark { "dark" } else { "light" };
                shoot(&window, width, 1140, &format!("readiness-{size}-{mode}"));
            }
        }
    }
}
