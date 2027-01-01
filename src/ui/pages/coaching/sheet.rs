//! The training sheet: one row per week, its sessions side by side.
//!
//! Every session is drawn on one scale, so wider is longer and taller is
//! harder, across the whole plan. A week has one drawing area, not one per
//! session, because a plan can run to 96 weeks. The sessions over it are
//! buttons, so the keyboard and a screen reader can reach each one.

use adw::prelude::*;
use adw::subclass::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::data::workout::Workout;
use crate::training::plan_outline::{PlanWeek, SessionState};
use crate::training::program::{Phase, PlannedSession};
use crate::ui::widgets::workout_graph::draw_segments;

/// How tall a workout is drawn.
pub(super) const CHART_HEIGHT: i32 = 42;

/// Between two sessions.
const GAP: f64 = 6.0;

/// The narrowest a session is drawn while there is room: enough for its day.
const MIN_WIDTH: f64 = 42.0;

/// How solid a workout is drawn. The same as [`draw_segments`]' other caller.
const SOLID: f64 = 0.65;
/// A missed session, and the workout a suggestion would replace.
pub(super) const FADED: f64 = 0.25;

/// The scale every week of a sheet is drawn on.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Scale {
    /// Minutes in the longest week.
    minutes: u32,
    /// Sessions in the fullest week, whose gaps take room too.
    sessions: usize,
}

impl Scale {
    fn of(weeks: &[PlanWeek]) -> Self {
        Self {
            minutes: weeks
                .iter()
                .map(|w| {
                    week_minutes(w)
                        .iter()
                        .fold(0, |a: u32, m| a.saturating_add(*m))
                })
                .max()
                .unwrap_or(0),
            sessions: weeks.iter().map(|w| w.sessions.len()).max().unwrap_or(0),
        }
    }
}

fn week_minutes(week: &PlanWeek) -> Vec<u32> {
    week.sessions
        .iter()
        .map(|(s, _)| s.duration_secs / 60)
        .collect()
}

/// Where each session goes in a strip `width` wide: its left edge and width.
///
/// A short session is widened until its day can be read, and when that leaves
/// too little room the longer ones give way. Nothing ever passes the edge.
fn spans(minutes: &[u32], scale: Scale, width: f64) -> Vec<(f64, f64)> {
    if minutes.is_empty() {
        return Vec::new();
    }
    let room = |sessions: usize| (width - GAP * (sessions.max(1) - 1) as f64).max(0.0);
    let per_minute = room(scale.sessions.max(minutes.len())) / f64::from(scale.minutes.max(1));
    let room = room(minutes.len());
    let least = MIN_WIDTH.min(room / minutes.len() as f64);

    let mut widths: Vec<f64> = minutes
        .iter()
        .map(|m| (f64::from(*m) * per_minute).max(least))
        .collect();
    let total: f64 = widths.iter().sum();
    if total > room {
        let spare = total - least * widths.len() as f64;
        let keep = (room - least * widths.len() as f64) / spare;
        for w in &mut widths {
            *w = least + (*w - least) * keep;
        }
    }

    let mut left = 0.0;
    widths
        .into_iter()
        .map(|w| {
            let at = (left, w);
            left += w + GAP;
            at
        })
        .collect()
}

mod imp {
    use super::*;

    /// Lays a strip out: the drawing behind, a button over each session.
    #[derive(Default)]
    pub struct StripLayout {
        pub(super) minutes: RefCell<Vec<u32>>,
        pub(super) scale: Cell<Scale>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for StripLayout {
        const NAME: &'static str = "PlanStripLayout";
        type Type = super::StripLayout;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for StripLayout {}

    impl LayoutManagerImpl for StripLayout {
        fn measure(
            &self,
            widget: &gtk::Widget,
            orientation: gtk::Orientation,
            _for_size: i32,
        ) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                // The same for every week, whatever it holds, so the columns
                // line up. The sessions fit themselves into what there is.
                return (240, 480, -1, -1);
            }
            let tallest = children(widget)
                .map(|c| c.measure(orientation, -1).1)
                .max()
                .unwrap_or(0);
            (tallest, tallest, -1, -1)
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, height: i32, _baseline: i32) {
            let mut children = children(widget);
            if let Some(drawing) = children.next() {
                drawing.size_allocate(&gtk::Allocation::new(0, 0, width, height), -1);
            }
            for (child, (left, wide)) in children.zip(self.obj().spans(width)) {
                // Edges are rounded, not widths, so the button ends where the
                // drawing does.
                let (from, to) = (left.round() as i32, (left + wide).round() as i32);
                child.size_allocate(&gtk::Allocation::new(from, 0, to - from, height), -1);
            }
        }
    }

    fn children(widget: &gtk::Widget) -> impl Iterator<Item = gtk::Widget> {
        std::iter::successors(widget.first_child(), |w| w.next_sibling())
    }
}

glib::wrapper! {
    pub struct StripLayout(ObjectSubclass<imp::StripLayout>)
        @extends gtk::LayoutManager;
}

impl StripLayout {
    fn new() -> Self {
        glib::Object::new()
    }

    fn set(&self, minutes: Vec<u32>, scale: Scale) {
        *self.imp().minutes.borrow_mut() = minutes;
        self.imp().scale.set(scale);
        self.layout_changed();
    }

    /// Where the sessions are in a strip `width` wide. The drawing and the
    /// buttons both ask this.
    fn spans(&self, width: i32) -> Vec<(f64, f64)> {
        spans(
            &self.imp().minutes.borrow(),
            self.imp().scale.get(),
            f64::from(width),
        )
    }
}

/// Something to say about a week's session, with a button to act on it.
pub(super) struct Note {
    /// The week it belongs under, 1-based.
    pub week: u32,
    pub text: String,
    pub button: &'static str,
    pub tooltip: String,
    pub on_press: Box<dyn Fn()>,
}

/// Opens the session with this calendar entry id, from the widget pressed.
type OpenSession = Rc<dyn Fn(i64, &gtk::Widget)>;

pub(super) struct Sheet {
    root: gtk::Box,
    on_open: RefCell<OpenSession>,
    rows: RefCell<Vec<WeekRow>>,
}

impl Sheet {
    pub fn new() -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["card"])
            .overflow(gtk::Overflow::Hidden)
            .build();
        Self {
            root,
            on_open: RefCell::new(Rc::new(|_, _| {})),
            rows: RefCell::new(Vec::new()),
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// What pressing a session does. Set it before the first [`Self::set`].
    pub fn connect_open(&self, open: impl Fn(i64, &gtk::Widget) + 'static) {
        *self.on_open.borrow_mut() = Rc::new(open);
    }

    /// Show `weeks`. The rows already there are filled again, not replaced, so
    /// a reload keeps the keyboard where it was and builds nothing twice.
    pub fn set(
        &self,
        weeks: &[PlanWeek],
        mut notes: Vec<Note>,
        library: &Rc<Vec<Workout>>,
        ftp_watts: u32,
    ) {
        let mut rows = self.rows.borrow_mut();
        while rows.len() > weeks.len() {
            if let Some(row) = rows.pop() {
                self.root.remove(&row.root);
            }
        }
        while rows.len() < weeks.len() {
            let row = WeekRow::new(Rc::clone(&self.on_open.borrow()));
            self.root.append(&row.root);
            rows.push(row);
        }

        let scale = Scale::of(weeks);
        for (row, week) in rows.iter().zip(weeks) {
            let (own, rest) = notes.into_iter().partition(|n| n.week == week.number);
            notes = rest;
            row.set(week, scale, own, library, ftp_watts);
        }
    }
}

/// What the strip's drawing needs to know.
#[derive(Default)]
struct Drawn {
    library: Rc<Vec<Workout>>,
    /// Each session's place in the library, when it is there, and how solid.
    sessions: Vec<(Option<usize>, f64)>,
    ftp_watts: u32,
}

struct WeekRow {
    on_open: OpenSession,
    root: gtk::Box,
    name: gtk::Label,
    date: gtk::Label,
    recovery: gtk::Label,
    strip: gtk::Box,
    layout: StripLayout,
    drawing: gtk::DrawingArea,
    drawn: Rc<RefCell<Drawn>>,
    sessions: RefCell<Vec<SessionButton>>,
    empty: gtk::Label,
    notes: gtk::Box,
    load: gtk::Label,
}

fn caption(classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::builder().xalign(0.0).build();
    label.add_css_class("caption");
    for class in classes {
        label.add_css_class(class);
    }
    label
}

impl WeekRow {
    fn new(on_open: OpenSession) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .css_classes(["plan-week"])
            .accessible_role(gtk::AccessibleRole::Group)
            .build();

        let start = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .width_request(84)
            .build();
        let name = gtk::Label::builder()
            .xalign(0.0)
            .css_classes(["heading"])
            .build();
        let date = caption(&["dim-label"]);
        let recovery = caption(&["dim-label"]);
        recovery.set_label("Recovery");
        start.append(&name);
        start.append(&date);
        start.append(&recovery);
        root.append(&start);

        let middle = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .hexpand(true)
            .build();
        let layout = StripLayout::new();
        let strip = gtk::Box::builder().hexpand(true).build();
        strip.set_layout_manager(Some(layout.clone()));
        let drawing = gtk::DrawingArea::builder()
            .content_height(CHART_HEIGHT)
            .can_target(false)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let drawn = Rc::new(RefCell::new(Drawn::default()));
        drawing.set_draw_func({
            let drawn = Rc::clone(&drawn);
            let layout = layout.clone();
            move |area, cr, width, _| draw_week(area, cr, &drawn.borrow(), &layout.spans(width))
        });
        strip.append(&drawing);
        middle.append(&strip);
        let empty = caption(&["dim-label"]);
        empty.set_label("No sessions");
        middle.append(&empty);
        let notes = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        middle.append(&notes);
        root.append(&middle);

        let end = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .width_request(36)
            .build();
        let load = gtk::Label::builder()
            .xalign(1.0)
            .css_classes(["heading", "numeric"])
            .build();
        let unit = caption(&["dim-label"]);
        unit.set_xalign(1.0);
        unit.set_label("TSS");
        end.append(&load);
        end.append(&unit);
        root.append(&end);

        Self {
            on_open,
            root,
            name,
            date,
            recovery,
            strip,
            layout,
            drawing,
            drawn,
            sessions: RefCell::new(Vec::new()),
            empty,
            notes,
            load,
        }
    }

    fn set(
        &self,
        week: &PlanWeek,
        scale: Scale,
        notes: Vec<Note>,
        library: &Rc<Vec<Workout>>,
        ftp_watts: u32,
    ) {
        let recovers = week.phase == Phase::Recovery;
        if week.current {
            self.root.add_css_class("current");
            self.name.add_css_class("accent");
            self.name.set_label("This week");
        } else {
            self.root.remove_css_class("current");
            self.name.remove_css_class("accent");
            self.name.set_label(&format!("Week {}", week.number));
        }
        self.date
            .set_label(&week.monday.format("%-d %b").to_string());
        self.recovery.set_visible(recovers);
        self.load.set_label(&format!("{:.0}", week.load));
        self.root
            .update_property(&[gtk::accessible::Property::Label(&format!(
                "Week {}, from {}{}{}",
                week.number,
                week.monday.format("%-d %B"),
                if recovers { ", recovery" } else { "" },
                if week.current { ", this week" } else { "" },
            ))]);

        let mut buttons = self.sessions.borrow_mut();
        while buttons.len() > week.sessions.len() {
            if let Some(button) = buttons.pop() {
                self.strip.remove(&button.root);
            }
        }
        while buttons.len() < week.sessions.len() {
            let button = SessionButton::new(Rc::clone(&self.on_open));
            self.strip.append(&button.root);
            buttons.push(button);
        }
        for (button, (session, state)) in buttons.iter().zip(&week.sessions) {
            button.set(session, *state);
        }
        self.strip.set_visible(!week.sessions.is_empty());
        self.empty.set_visible(week.sessions.is_empty());

        *self.drawn.borrow_mut() = Drawn {
            library: Rc::clone(library),
            sessions: week
                .sessions
                .iter()
                .map(|(s, state)| {
                    let at = library.iter().position(|w| w.id == s.workout_id);
                    let missed = *state == SessionState::Missed;
                    (at, if missed { FADED } else { SOLID })
                })
                .collect(),
            ftp_watts,
        };
        self.layout.set(week_minutes(week), scale);
        self.drawing.queue_draw();

        while let Some(old) = self.notes.first_child() {
            self.notes.remove(&old);
        }
        self.notes.set_visible(!notes.is_empty());
        for note in notes {
            self.notes.append(&note_row(note));
        }
    }
}

fn note_row(note: Note) -> gtk::Box {
    let row = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .build();
    let text = caption(&["dim-label"]);
    text.set_label(&note.text);
    text.set_hexpand(true);
    text.set_wrap(true);
    row.append(&text);
    let button = gtk::Button::builder()
        .label(note.button)
        .css_classes(["text-button", "flat"])
        .valign(gtk::Align::Center)
        .tooltip_text(&note.tooltip)
        .build();
    let on_press = note.on_press;
    button.connect_clicked(move |_| on_press());
    row.append(&button);
    row
}

/// One session: room for its drawing, its name, its day and what became of it.
struct SessionButton {
    /// The calendar entry shown now; a reload may put another here.
    entry_id: Rc<Cell<i64>>,
    root: gtk::Button,
    name: gtk::Label,
    day: gtk::Label,
    state: gtk::Label,
}

impl SessionButton {
    fn new(on_open: OpenSession) -> Self {
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        let name = caption(&[]);
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        name.set_margin_top(CHART_HEIGHT + 6);
        content.append(&name);
        let under = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(6)
            .build();
        let day = caption(&["dim-label"]);
        let state = caption(&[]);
        for label in [&day, &state] {
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            under.append(label);
        }
        content.append(&under);
        let root = gtk::Button::builder()
            .child(&content)
            .css_classes(["flat", "plan-session"])
            .build();
        let entry_id = Rc::new(Cell::new(0));
        root.connect_clicked({
            let entry_id = Rc::clone(&entry_id);
            move |btn| on_open(entry_id.get(), btn.upcast_ref())
        });
        Self {
            entry_id,
            root,
            name,
            day,
            state,
        }
    }

    fn set(&self, session: &PlannedSession, state: SessionState) {
        self.entry_id.set(session.entry_id);
        self.name.set_label(&session.workout_name);
        self.day
            .set_label(&session.date.format("%a %-d").to_string());
        self.state.set_label(state_word(state).unwrap_or_default());
        self.state.set_visible(state_word(state).is_some());
        let (on, off) = match state {
            SessionState::Ridden => ("success", "dim-label"),
            _ => ("dim-label", "success"),
        };
        self.state.remove_css_class(off);
        self.state.add_css_class(on);

        let said = session_said(session, state);
        self.root.set_tooltip_text(Some(&said));
        self.root
            .update_property(&[gtk::accessible::Property::Label(&said)]);
    }
}

fn state_word(state: SessionState) -> Option<&'static str> {
    match state {
        SessionState::Ridden => Some("Ridden"),
        SessionState::TrainedOtherwise => Some("Other ride"),
        SessionState::Missed => Some("Missed"),
        SessionState::Planned => None,
    }
}

/// The whole session in words: the tooltip, and what a screen reader says.
fn session_said(session: &PlannedSession, state: SessionState) -> String {
    let what = format!(
        "{}, {}, {} minutes",
        session.workout_name,
        session.date.format("%A %-d %B"),
        session.duration_secs / 60
    );
    match state {
        SessionState::Ridden => format!("{what}, ridden"),
        SessionState::TrainedOtherwise => format!("{what}, you rode something else that day"),
        SessionState::Missed => format!("{what}, missed"),
        SessionState::Planned => what,
    }
}

fn draw_week(
    area: &gtk::DrawingArea,
    cr: &gtk::cairo::Context,
    drawn: &Drawn,
    spans: &[(f64, f64)],
) {
    let tall = f64::from(CHART_HEIGHT);
    for ((at, alpha), (left, wide)) in drawn.sessions.iter().zip(spans) {
        match at.and_then(|i| drawn.library.get(i)) {
            Some(workout) => draw_segments(
                cr,
                workout,
                drawn.ftp_watts,
                (*left, 0.0, *wide, tall),
                |_| *alpha,
            ),
            // Not in the library: its length is known, its shape is not.
            None => {
                let fg = area.color();
                cr.set_source_rgba(
                    f64::from(fg.red()),
                    f64::from(fg.green()),
                    f64::from(fg.blue()),
                    alpha * 0.3,
                );
                cr.rectangle(*left, tall / 2.0, *wide, tall / 2.0);
                cr.fill().ok();
            }
        }
    }
}

/// One workout on its own, drawn as the sheet draws it.
pub(super) fn picture(
    workout: &Workout,
    ftp_watts: u32,
    width: i32,
    faded: bool,
) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(width)
        .content_height(CHART_HEIGHT)
        .halign(gtk::Align::Start)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let workout = workout.clone();
    let alpha = if faded { FADED } else { SOLID };
    area.set_draw_func(move |_, cr, w, h| {
        let rect = (0.0, 0.0, f64::from(w), f64::from(h));
        draw_segments(cr, &workout, ftp_watts, rect, |_| alpha);
    });
    area
}

#[cfg(test)]
mod tests {
    use super::super::plan::testing::{date, session};
    use super::*;

    fn ends(spans: &[(f64, f64)]) -> f64 {
        spans.last().map_or(0.0, |(left, wide)| left + wide)
    }

    #[test]
    fn should_draw_every_week_on_one_scale() {
        // An hour is as wide in a short week as in the longest one.
        let scale = Scale {
            minutes: 240,
            sessions: 3,
        };
        let long = spans(&[60, 90, 90], scale, 492.0);
        let short = spans(&[60], scale, 492.0);
        assert_eq!(long[0], (0.0, 120.0));
        assert_eq!(short, [(0.0, 120.0)]);
        assert_eq!(long[1], (126.0, 180.0));
        assert_eq!(ends(&long), 492.0, "the longest week fills the row");
    }

    #[test]
    fn should_widen_a_short_session_and_take_it_from_the_long_ones() {
        let scale = Scale {
            minutes: 200,
            sessions: 2,
        };
        let s = spans(&[10, 190], scale, 406.0);
        assert_eq!(s[0], (0.0, MIN_WIDTH));
        assert!((ends(&s) - 406.0).abs() < 1e-6, "{s:?}");
    }

    #[test]
    fn should_never_pass_the_edge() {
        for minutes in [
            vec![0; 3],
            vec![60; 30],
            vec![600, 1],
            vec![u32::MAX / 60; 2],
        ] {
            let scale = Scale {
                minutes: minutes.iter().fold(0, |a: u32, m| a.saturating_add(*m)),
                sessions: minutes.len(),
            };
            for width in [0.0, 100.0, 480.0] {
                let s = spans(&minutes, scale, width);
                assert_eq!(s.len(), minutes.len());
                assert!(s.iter().all(|(l, w)| l.is_finite() && *w >= 0.0), "{s:?}");
                let gaps = GAP * (minutes.len() - 1) as f64;
                assert!(ends(&s) <= width.max(gaps) + 1e-6, "{width}: {s:?}");
            }
        }
        assert!(spans(&[], Scale::default(), 480.0).is_empty());
    }

    #[test]
    fn should_say_a_session_in_full() {
        let s = session(1, date(2027, 1, 1), false);
        assert_eq!(
            session_said(&s, SessionState::Planned),
            "Threshold, Friday 1 January, 60 minutes"
        );
        assert_eq!(
            session_said(&s, SessionState::Missed),
            "Threshold, Friday 1 January, 60 minutes, missed"
        );
        assert!(
            session_said(&s, SessionState::TrainedOtherwise).ends_with("something else that day")
        );
    }
}
