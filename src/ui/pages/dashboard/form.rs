//! The top of the page: form on its dial, today's verdict, and what each session would do.

use adw::prelude::*;
use gtk::glib;
use std::cell::RefCell;
use std::rc::Rc;

use super::words;
use crate::training::fitness::LoadMetrics;
use crate::training::today::{Choice, Session, Source};
use crate::ui::widgets::form_gauge::{signed, FormGauge};

/// The first session, and at most two to hold up against it.
const BUTTONS: usize = 3;
const ROWS: [&str; 3] = ["Form", "Fatigue", "Fitness"];

/// Form, fatigue and fitness as the table writes them. Fatigue and fitness carry a decimal:
/// one ride moves fitness by less than a whole point.
fn figures(metrics: &LoadMetrics) -> [String; 3] {
    [
        signed(metrics.tsb()),
        format!("{:.1}", metrics.atl),
        format!("{:.1}", metrics.ctl),
    ]
}

/// How the words for whose idea a session was are set: in the accent colour, unless it was
/// nobody's.
pub fn source_classes(source: Option<Source>) -> &'static [&'static str] {
    match source {
        Some(Source::Coach | Source::Planned | Source::Suggested) => &["caption-heading", "accent"],
        _ => &["caption", "dim-label"],
    }
}

/// What the buttons and the table are filled from.
#[derive(Default)]
struct Shown {
    /// `None` before the first ride.
    now: Option<LoadMetrics>,
    /// The first session, then the comparisons. Empty once today is done.
    sessions: Vec<Session>,
}

pub struct FormSection {
    root: gtk::Box,
    gauge: FormGauge,
    headline: gtk::Label,
    reason: gtk::Label,
    picker: gtk::Box,
    source: gtk::Label,
    compare: gtk::Box,
    buttons: [gtk::ToggleButton; BUTTONS],
    after: gtk::Label,
    now: [gtk::Label; 3],
    tonight_head: gtk::Label,
    tonight: [gtk::Label; 3],
    closing: gtk::Label,
    shown: RefCell<Shown>,
    on_pick: Box<dyn Fn(usize)>,
}

impl FormSection {
    /// `on_pick` is told which session the rider looks at: 0 is the first, and the comparisons
    /// follow. [`Self::set`] does not report what it leaves picked; ask [`Self::picked`].
    pub fn new(on_pick: impl Fn(usize) + 'static) -> Rc<Self> {
        let label = |classes: &[&str]| {
            gtk::Label::builder()
                .css_classes(classes)
                .xalign(0.0)
                .wrap(true)
                // Asks for little and takes what there is: a long sentence must wrap, not
                // widen the column.
                .max_width_chars(24)
                .build()
        };
        let column = |spacing| {
            gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(spacing)
                .build()
        };

        let headline = label(&["title-2"]);
        let reason = label(&[]);
        let words = column(6);
        words.append(&headline);
        words.append(&reason);

        let buttons = std::array::from_fn(|_| {
            gtk::ToggleButton::builder()
                .can_shrink(true)
                .hexpand(true)
                .build()
        });
        for other in &buttons[1..] {
            other.set_group(Some(&buttons[0]));
        }
        let source = label(&["caption-heading", "accent"]);
        source.set_wrap(false);
        let compare = column(6);
        compare.append(
            &gtk::Label::builder()
                .label("Compare with")
                .css_classes(["caption", "dim-label"])
                .xalign(0.0)
                .build(),
        );
        let others = gtk::Box::builder()
            .css_classes(["linked"])
            .homogeneous(true)
            .build();
        others.append(&buttons[1]);
        others.append(&buttons[2]);
        compare.append(&others);
        let picker = column(6);
        picker.append(&source);
        picker.append(&buttons[0]);
        picker.append(&compare);

        let table = gtk::Grid::builder()
            .column_spacing(18)
            .row_spacing(6)
            .build();
        let number = |classes: &[&str]| {
            gtk::Label::builder()
                .css_classes(classes)
                .xalign(1.0)
                .width_chars(6)
                .build()
        };
        let after = label(&["caption", "dim-label"]);
        after.set_wrap(false);
        after.set_hexpand(true);
        let now_head = number(&["caption", "dim-label"]);
        now_head.set_label("Now");
        let tonight_head = number(&["caption", "dim-label"]);
        tonight_head.set_label("Tonight");
        table.attach(&after, 0, 0, 1, 1);
        table.attach(&now_head, 1, 0, 1, 1);
        table.attach(&tonight_head, 2, 0, 1, 1);
        let now = [0; 3].map(|_| number(&["numeric"]));
        let tonight = [0; 3].map(|_| number(&["heading", "numeric"]));
        for (i, name) in ROWS.into_iter().enumerate() {
            let row = i as i32 + 1;
            table.attach(
                &gtk::Label::builder().label(name).xalign(0.0).build(),
                0,
                row,
                1,
                1,
            );
            table.attach(&now[i], 1, row, 1, 1);
            table.attach(&tonight[i], 2, row, 1, 1);
        }
        let closing = label(&["caption"]);

        let side = column(18);
        side.set_hexpand(true);
        side.set_valign(gtk::Align::Center);
        side.append(&words);
        side.append(&picker);
        side.append(&table);
        side.append(&closing);

        let gauge = FormGauge::new();
        gauge.widget().set_valign(gtk::Align::Center);
        let content = gtk::Box::builder()
            .spacing(18)
            .margin_top(18)
            .margin_bottom(18)
            .margin_start(12)
            .margin_end(18)
            .build();
        content.append(gauge.widget());
        content.append(&side);
        let root = gtk::Box::builder().css_classes(["card"]).build();
        root.append(&content);

        let section = Rc::new(Self {
            root,
            gauge,
            headline,
            reason,
            picker,
            source,
            compare,
            buttons,
            after,
            now,
            tonight_head,
            tonight,
            closing,
            shown: RefCell::default(),
            on_pick: Box::new(on_pick),
        });
        for (i, button) in section.buttons.iter().enumerate() {
            button.connect_toggled(glib::clone!(
                // Weak: the section owns the button.
                #[weak]
                section,
                move |button| {
                    if button.is_active() {
                        section.show(i);
                        (section.on_pick)(i);
                    }
                }
            ));
        }
        section
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Show the day. `now` is `None` before the first ride, `choice` once today is done.
    pub fn set(
        &self,
        (headline, reason): (&str, String),
        now: Option<LoadMetrics>,
        choice: Option<&Choice>,
    ) {
        self.headline.set_label(headline);
        self.reason.set_label(&reason);

        let sessions: Vec<Session> = choice
            .map(|c| {
                std::iter::once(&c.first)
                    .chain(&c.compare)
                    .take(BUTTONS)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let source = choice.map(|c| c.source);
        self.source.set_label(source.map_or("", |s| s.label()));
        self.source.set_css_classes(source_classes(source));
        for (i, button) in self.buttons.iter().enumerate() {
            button.set_visible(i < sessions.len());
            if let Some(session) = sessions.get(i) {
                button.set_label(session.name());
                button.set_tooltip_text(Some(&match session {
                    Session::Rest => "See form after a day without a ride".to_string(),
                    Session::Ride(w) => format!(
                        "See form after {}: {} min, TSS {:.0}",
                        w.name,
                        w.duration_secs / 60,
                        w.tss
                    ),
                }));
            }
        }
        // One button is nothing to pick from.
        self.picker.set_visible(sessions.len() > 1);
        self.compare.set_visible(sessions.len() > 1);

        // A reload that offers the same sessions leaves the rider's pick alone.
        let same = {
            let shown = self.shown.borrow();
            shown.sessions.len() == sessions.len()
                && shown
                    .sessions
                    .iter()
                    .zip(&sessions)
                    .all(|(a, b)| a.name() == b.name())
        };
        *self.shown.borrow_mut() = Shown { now, sessions };
        if !same {
            self.buttons[0].set_active(true);
        }
        self.show(self.picked());
    }

    /// The session the rider is looking at.
    pub fn picked(&self) -> usize {
        self.buttons
            .iter()
            .position(|b| b.is_active())
            .unwrap_or_default()
    }

    /// Project the day with the session of button `index`.
    fn show(&self, index: usize) {
        let shown = self.shown.borrow();
        let session = shown.sessions.get(index);
        let tonight = shown.now.zip(session).map(|(now, s)| now.after(s.tss()));
        self.gauge.set(
            shown.now.map(|m| m.tsb()),
            tonight.as_ref().map(LoadMetrics::tsb),
        );

        self.after.set_label(match session {
            Some(Session::Ride(_)) => "With this session",
            Some(Session::Rest) => "With a day’s rest",
            None => "",
        });
        let write = |labels: &[gtk::Label; 3], metrics: Option<&LoadMetrics>| {
            let texts = metrics.map(figures).unwrap_or(["—"; 3].map(String::from));
            for (label, text) in labels.iter().zip(texts) {
                label.set_label(&text);
            }
        };
        write(&self.now, shown.now.as_ref());
        write(&self.tonight, tonight.as_ref());
        for label in self.tonight.iter().chain([&self.tonight_head]) {
            label.set_visible(tonight.is_some());
        }
        // With no tonight beside them, these are the figures to read.
        for label in &self.now {
            label.set_css_classes(if tonight.is_some() {
                &["numeric"]
            } else {
                &["heading", "numeric"]
            });
        }
        self.closing.set_visible(tonight.is_some());
        if let (Some(session), Some(tonight)) = (session, &tonight) {
            let harder = shown.sessions[1..]
                .iter()
                .find(|other| index == 0 && other.tss() > session.tss());
            self.closing.set_label(&words::tonight(
                session,
                tonight.tsb(),
                harder.map(Session::name),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_show_what_one_ride_does_to_fitness() {
        let now = LoadMetrics {
            ctl: 10.9,
            atl: 1.1,
            ..Default::default()
        };
        assert_eq!(figures(&now), ["+10", "1.1", "10.9"]);
        assert_eq!(figures(&now.after(45.0)), ["+5", "7.1", "12.0"]);
        assert_eq!(figures(&now.after(0.0)), figures(&now));
    }
}
