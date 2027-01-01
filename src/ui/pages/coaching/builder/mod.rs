//! The plan builder: the questions on one side, what they add up to on the
//! other, and one press that asks the coach.
//!
//! Every answer is a choice from a list, never free text, so the coach is told
//! the same fixed words for the same answers (see
//! [`crate::data::training_profile`]). The outline is drawn from local rules and
//! costs nothing; only Build Plan uses the rider's AI key.

mod outline;
#[cfg(test)]
mod shots;
pub(super) mod words;

use adw::prelude::*;
use chrono::{Datelike, Duration, Local, NaiveDate};
use sqlx::SqlitePool;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use crate::ai::coach::{build_program_prompt, design_program, ProgramContext};
use crate::ai::context::{weekday_name, workouts_as_options};
use crate::ai::plan_draft::PlanDraft;
use crate::data::training_profile::{
    Approach, BackToBack, Experience, Goal, Length, Recovery, TrainingProfile, MAX_EVENT_WEEK,
    ROLLING_WEEKS,
};
use crate::data::{ai_cache, athlete::AthleteProfile, db, keystore, settings, workout::Workout};
use crate::training::fitness::compute_load_metrics;
use crate::training::plan_outline;
use crate::ui::widgets::day_toggles::DayToggles;
use crate::ui::AiFailure;

use super::data::load_program_prompt_data;
use outline::Outline;

/// Weeks ahead the event date opens on when none is saved: a typical build
/// towards a target event.
const DEFAULT_EVENT_WEEKS: i64 = 12;

/// The draft waiting for the rider's yes, shared with the page that shows it.
pub(super) type DraftSlot = Rc<RefCell<Option<PlanDraft>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Ready,
    Building,
    Failed(AiFailure),
}

/// The row under the outline, in words.
#[derive(Debug, PartialEq, Eq)]
struct Footer {
    /// The build button's label. `None` without a key to build with.
    build: Option<&'static str>,
    text: &'static str,
    error: bool,
}

fn footer(status: Status, has_key: bool, has_draft: bool) -> Footer {
    let say = |build, text, error| Footer { build, text, error };
    match status {
        Status::Building => say(
            Some("Build Plan"),
            "The coach is building your plan. You can leave this page.",
            false,
        ),
        _ if !has_key => say(
            None,
            "Building a plan needs an AI key. Add yours in Preferences.",
            false,
        ),
        Status::Failed(AiFailure::Declined) => say(
            Some("Try Again"),
            "The coach declined to build this plan. Nothing was changed.",
            true,
        ),
        Status::Failed(AiFailure::DataUnavailable) => say(
            Some("Try Again"),
            "Your training history could not be read, so the coach was not asked.",
            true,
        ),
        Status::Failed(_) => say(
            Some("Try Again"),
            "The coach could not build a plan. Nothing was changed.",
            true,
        ),
        Status::Ready if has_draft => say(
            Some("Build Plan"),
            "Building again uses your AI key once more",
            false,
        ),
        Status::Ready => say(Some("Build Plan"), "Uses your AI key once", false),
    }
}

fn api_key() -> Option<String> {
    keystore::get_secret(keystore::KEY_ANTHROPIC)
        .unwrap_or(None)
        .filter(|k| !k.trim().is_empty())
}

/// What the builder tells the page it sits in.
pub(super) struct Links {
    pub show_draft: Box<dyn Fn()>,
    /// The saved answers changed.
    pub on_profile: Box<dyn Fn(&TrainingProfile)>,
}

pub(super) struct Builder {
    page: adw::NavigationPage,
    profile: RefCell<TrainingProfile>,
    /// What is in the database, so that nothing is written twice.
    saved: RefCell<Option<TrainingProfile>>,
    start: Cell<NaiveDate>,
    mondays: RefCell<Vec<NaiveDate>>,
    time_off: RefCell<HashSet<NaiveDate>>,
    /// Set once the saved answers are in, so a later visit cannot undo the
    /// ones being changed.
    loaded: Cell<bool>,
    rows: Rows,
    outline_title: gtk::Label,
    outline_text: gtk::Label,
    outline: Outline,
    hint: gtk::Label,
    draft_btn: gtk::Button,
    build_btn: gtk::Button,
    prefs_btn: gtk::Button,
    spinner: gtk::Spinner,
    footer: gtk::Label,
    status: Cell<Status>,
    /// Whether there is a key to build with. Kept, because the keyring is
    /// another process and the footer is redrawn on every answer.
    has_key: Cell<bool>,
    draft: DraftSlot,
    links: Links,
    athlete: Rc<RefCell<AthleteProfile>>,
    workouts: Rc<Vec<Workout>>,
    pool: SqlitePool,
    rt_handle: tokio::runtime::Handle,
    on_toast: Rc<dyn Fn(adw::Toast)>,
}

struct Rows {
    goal: adw::ComboRow,
    length: adw::ComboRow,
    event: adw::ActionRow,
    calendar: gtk::Calendar,
    start: adw::ComboRow,
    days: DayToggles,
    approach: adw::ComboRow,
    recovery: adw::ComboRow,
    back_to_back: adw::ComboRow,
    experience: adw::ComboRow,
}

/// A row that drops down a list of options. The chosen one is under the title,
/// where a long name has the whole row.
fn combo_row(title: &str) -> adw::ComboRow {
    adw::ComboRow::builder()
        .title(title)
        .use_subtitle(true)
        .css_classes(["property"])
        .build()
}

/// A combo row over a question's options, each with a line on when to pick it.
fn choice_row<T: Copy + 'static>(
    title: &str,
    options: &'static [T],
    describe: fn(T) -> words::Choice,
) -> adw::ComboRow {
    let row = combo_row(title);
    let names: Vec<&str> = options.iter().map(|o| describe(*o).0).collect();
    row.set_model(Some(&gtk::StringList::new(&names)));

    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let line = |classes: &[&str]| {
            gtk::Label::builder()
                .xalign(0.0)
                .wrap(true)
                .max_width_chars(36)
                .css_classes(classes.to_vec())
                .build()
        };
        let words = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .build();
        words.append(&line(&[]));
        words.append(&line(&["caption", "dim-label"]));
        let tick = gtk::Image::builder()
            .icon_name("object-select-symbolic")
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        item.bind_property("selected", &tick, "opacity")
            .transform_to(|_, on: bool| Some(if on { 1.0 } else { 0.0 }))
            .sync_create()
            .build();
        let root = gtk::Box::builder()
            .spacing(12)
            .margin_top(6)
            .margin_bottom(6)
            .build();
        root.append(&words);
        root.append(&tick);
        item.set_child(Some(&root));
    });
    factory.connect_bind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let Some(option) = options.get(item.position() as usize) else {
            return;
        };
        let (name, when) = describe(*option);
        let first = item
            .child()
            .and_then(|root| root.first_child())
            .and_then(|words| words.first_child())
            .and_downcast::<gtk::Label>();
        if let Some(label) = first {
            label.set_label(name);
            if let Some(second) = label.next_sibling().and_downcast::<gtk::Label>() {
                second.set_label(when);
            }
        }
    });
    row.set_list_factory(Some(&factory));
    row
}

fn select<T: PartialEq>(row: &adw::ComboRow, options: &[T], value: &T) {
    if let Some(at) = options.iter().position(|o| o == value) {
        row.set_selected(at as u32);
    }
}

impl Rows {
    fn new() -> Self {
        let calendar = gtk::Calendar::new();
        let picker = gtk::MenuButton::builder()
            .icon_name("x-office-calendar-symbolic")
            .tooltip_text("Choose the Date of Your Event")
            .css_classes(["flat"])
            .valign(gtk::Align::Center)
            .popover(&gtk::Popover::builder().child(&calendar).build())
            .build();
        let event = adw::ActionRow::builder()
            .title("Event date")
            .css_classes(["property"])
            .activatable_widget(&picker)
            .build();
        event.add_suffix(&picker);
        Self {
            goal: choice_row("Training for", &Goal::ALL, words::goal),
            length: choice_row("Length", &Length::ALL, words::length),
            event,
            calendar,
            start: combo_row("Starts"),
            days: DayToggles::new(&[]),
            approach: choice_row("Approach", &Approach::ALL, words::approach),
            recovery: choice_row(
                "The day after a hard session",
                &Recovery::ALL,
                words::recovery,
            ),
            back_to_back: choice_row(
                "Two hard days in a row",
                &BackToBack::ALL,
                words::back_to_back,
            ),
            experience: choice_row("Structured training", &Experience::ALL, words::experience),
        }
    }

    fn list(&self) -> gtk::ListBox {
        let list = gtk::ListBox::builder()
            .css_classes(["boxed-list"])
            .selection_mode(gtk::SelectionMode::None)
            .valign(gtk::Align::Start)
            .build();
        list.append(&self.goal);
        list.append(&self.length);
        list.append(&self.event);
        list.append(&self.start);

        let days = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        days.append(
            &gtk::Label::builder()
                .label("Training days")
                .xalign(0.0)
                .css_classes(["caption", "dim-label"])
                .build(),
        );
        self.days.widget().set_halign(gtk::Align::Start);
        days.append(self.days.widget());
        list.append(
            &adw::PreferencesRow::builder()
                .title("Training days")
                .activatable(false)
                .focusable(false)
                .child(&days)
                .build(),
        );

        list.append(&self.approach);
        list.append(&self.recovery);
        list.append(&self.back_to_back);
        list.append(&self.experience);
        list
    }
}

fn to_naive(date: &glib::DateTime) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(date.year(), date.month() as u32, date.day_of_month() as u32)
}

fn to_glib(date: NaiveDate) -> Option<glib::DateTime> {
    glib::DateTime::from_local(
        date.year(),
        date.month() as i32,
        date.day() as i32,
        12,
        0,
        0.0,
    )
    .ok()
}

impl Builder {
    #[allow(clippy::too_many_arguments)] // page constructor wiring
    pub fn new(
        pool: SqlitePool,
        rt_handle: tokio::runtime::Handle,
        athlete: Rc<RefCell<AthleteProfile>>,
        workouts: Rc<Vec<Workout>>,
        on_toast: Rc<dyn Fn(adw::Toast)>,
        draft: DraftSlot,
        links: Links,
    ) -> Rc<Self> {
        let label = |classes: &[&str]| {
            gtk::Label::builder()
                .xalign(0.0)
                .wrap(true)
                .css_classes(classes.to_vec())
                .build()
        };
        let column = |spacing: i32| {
            gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(spacing)
                .build()
        };
        let headed = |title: &str, content: &gtk::Widget| {
            let section = column(12);
            let heading = label(&["heading"]);
            heading.set_label(title);
            section.append(&heading);
            section.append(content);
            section
        };

        let rows = Rows::new();
        let settings_side = headed("Training Profile", rows.list().upcast_ref());
        settings_side.set_width_request(342);

        let card = column(18);
        card.set_css_classes(&["card", "plan-offer"]);
        card.set_valign(gtk::Align::Start);
        let outline_title = label(&["title-3"]);
        let outline_text = label(&["dim-label"]);
        let words = column(6);
        words.append(&outline_title);
        words.append(&outline_text);
        card.append(&words);
        let outline = Outline::new();
        card.append(outline.widget());
        let hint = label(&["dim-label"]);
        hint.set_label(
            "The coach picks the workouts when you build. You see them before anything changes.",
        );
        card.append(&hint);

        let foot = gtk::Box::builder().spacing(12).build();
        let button = |text: &str, tooltip: &str| {
            gtk::Button::builder()
                .label(text)
                .tooltip_text(tooltip)
                .valign(gtk::Align::Center)
                .build()
        };
        let draft_btn = button("Show Draft", "Go back to the plan you have built");
        let build_btn = button("Build Plan", "Ask the coach for a plan from these answers");
        build_btn.add_css_class("suggested-action");
        let prefs_btn = button("Open Preferences", "Add your AI key");
        prefs_btn.set_action_name(Some("app.preferences"));
        let spinner = gtk::Spinner::new();
        let foot_text = label(&["caption", "dim-label"]);
        foot_text.set_hexpand(true);
        foot.append(&draft_btn);
        foot.append(&build_btn);
        foot.append(&prefs_btn);
        foot.append(&spinner);
        foot.append(&foot_text);
        card.append(&foot);
        let outline_side = headed("Outline", card.upcast_ref());
        outline_side.set_hexpand(true);

        let sides = gtk::Box::builder().spacing(24).build();
        sides.append(&settings_side);
        sides.append(&outline_side);
        let clamp = adw::Clamp::builder()
            .maximum_size(900)
            .margin_top(24)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .child(&sides)
            .build();
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&clamp)
            .build();
        // Side by side when there is room, the outline under the questions when
        // there is not.
        let bin = adw::BreakpointBin::builder()
            .width_request(516)
            .height_request(200)
            .child(&scroll)
            .build();
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            // What the two need beside each other. In sp, so that it grows with the text.
            990.0,
            adw::LengthUnit::Sp,
        ));
        narrow.add_setter(
            &sides,
            "orientation",
            Some(&gtk::Orientation::Vertical.to_value()),
        );
        bin.add_breakpoint(narrow);

        let page = adw::NavigationPage::builder()
            .title("New Plan")
            .tag("builder")
            .child(&bin)
            .build();

        let builder = Rc::new(Self {
            page,
            profile: RefCell::new(TrainingProfile::default()),
            saved: RefCell::new(None),
            start: Cell::new(words::start_mondays(Local::now().date_naive())[0]),
            mondays: RefCell::new(Vec::new()),
            time_off: RefCell::new(HashSet::new()),
            loaded: Cell::new(false),
            rows,
            outline_title,
            outline_text,
            outline,
            hint,
            draft_btn,
            build_btn,
            prefs_btn,
            spinner,
            footer: foot_text,
            status: Cell::new(Status::Ready),
            has_key: Cell::new(false),
            draft,
            links,
            athlete,
            workouts,
            pool,
            rt_handle,
            on_toast,
        });
        builder.connect_rows();
        builder.connect_page();
        builder.refresh_starts(Local::now().date_naive());
        builder.set_profile(TrainingProfile::default());
        builder
    }

    pub fn page(&self) -> &adw::NavigationPage {
        &self.page
    }

    /// Call `change` with the answers when `row` picks one of `options`.
    fn connect_choice<T: Copy + 'static>(
        self: &Rc<Self>,
        row: &adw::ComboRow,
        options: &'static [T],
        change: fn(&mut TrainingProfile, T),
    ) {
        // Weak: the builder holds the row (CLAUDE.md §2.4).
        let builder = Rc::downgrade(self);
        row.connect_selected_notify(move |row| {
            let (Some(builder), Some(option)) =
                (builder.upgrade(), options.get(row.selected() as usize))
            else {
                return;
            };
            change(&mut builder.profile.borrow_mut(), *option);
            builder.answers_changed();
        });
    }

    fn connect_rows(self: &Rc<Self>) {
        let rows = &self.rows;
        self.connect_choice(&rows.goal, &Goal::ALL, |p, v| p.goal = v);
        self.connect_choice(&rows.length, &Length::ALL, |p, v| p.length = v);
        self.connect_choice(&rows.approach, &Approach::ALL, |p, v| p.approach = v);
        self.connect_choice(&rows.recovery, &Recovery::ALL, |p, v| p.recovery = v);
        self.connect_choice(&rows.back_to_back, &BackToBack::ALL, |p, v| {
            p.back_to_back = v;
        });
        self.connect_choice(&rows.experience, &Experience::ALL, |p, v| p.experience = v);

        let weak = Rc::downgrade(self);
        rows.start.connect_selected_notify(move |row| {
            let Some(builder) = weak.upgrade() else {
                return;
            };
            let picked = builder
                .mondays
                .borrow()
                .get(row.selected() as usize)
                .copied();
            if let Some(monday) = picked {
                builder.start.set(monday);
                builder.answers_changed();
            }
        });
        let weak = Rc::downgrade(self);
        rows.days.connect_changed(move |_| {
            let Some(builder) = weak.upgrade() else {
                return;
            };
            let days = builder.rows.days.selected();
            builder.profile.borrow_mut().training_days = days;
            builder.answers_changed();
        });
        let weak = Rc::downgrade(self);
        rows.calendar.connect_day_selected(move |calendar| {
            let Some(builder) = weak.upgrade() else {
                return;
            };
            builder.profile.borrow_mut().event_date = to_naive(&calendar.date());
            builder.answers_changed();
        });
    }

    fn connect_page(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.build_btn.connect_clicked(move |_| {
            if let Some(builder) = weak.upgrade() {
                builder.build();
            }
        });
        let weak = Rc::downgrade(self);
        self.draft_btn.connect_clicked(move |_| {
            if let Some(builder) = weak.upgrade() {
                (builder.links.show_draft)();
            }
        });
        // Answers are kept on leaving, as everywhere else in the app: the next
        // rebuild reads them too.
        let weak = Rc::downgrade(self);
        self.page.connect_hidden(move |_| {
            if let Some(builder) = weak.upgrade() {
                builder.save_profile();
            }
        });
        let weak = Rc::downgrade(self);
        self.page.connect_showing(move |_| {
            if let Some(builder) = weak.upgrade() {
                builder.reload();
            }
        });
        // A key added in Preferences counts as soon as its window is left.
        let weak = Rc::downgrade(self);
        self.page.connect_realize(move |page| {
            let Some(window) = page.root().and_downcast::<gtk::Window>() else {
                return;
            };
            let weak = weak.clone();
            window.connect_is_active_notify(move |window| {
                let Some(builder) = weak.upgrade() else {
                    return;
                };
                if window.is_active() && builder.page.is_mapped() {
                    builder.has_key.set(api_key().is_some());
                    builder.show_footer();
                }
            });
        });
    }

    /// Put `profile` in the rows.
    fn set_profile(&self, mut profile: TrainingProfile) {
        let event = profile
            .event_date
            .unwrap_or(self.start.get() + Duration::weeks(DEFAULT_EVENT_WEEKS) + Duration::days(5));
        profile.event_date = Some(event);
        // The whole of it first: a row's handler writes only its own answer.
        *self.profile.borrow_mut() = profile.clone();
        let rows = &self.rows;
        select(&rows.goal, &Goal::ALL, &profile.goal);
        select(&rows.length, &Length::ALL, &profile.length);
        select(&rows.approach, &Approach::ALL, &profile.approach);
        select(&rows.recovery, &Recovery::ALL, &profile.recovery);
        select(&rows.back_to_back, &BackToBack::ALL, &profile.back_to_back);
        select(&rows.experience, &Experience::ALL, &profile.experience);
        rows.days.select(&profile.training_days);
        if let Some(date) = to_glib(event) {
            rows.calendar.select_day(&date);
        }
        self.answers_changed();
    }

    /// The answers as they are saved and sent: no date left over from a goal
    /// that had an event.
    fn answers(&self) -> TrainingProfile {
        let mut profile = self.profile.borrow().clone();
        if !profile.goal.has_event() {
            profile.event_date = None;
        }
        profile
    }

    /// Offer the Mondays still to come, keeping the one chosen while it is one.
    fn refresh_starts(&self, today: NaiveDate) {
        let mondays = words::start_mondays(today).to_vec();
        if *self.mondays.borrow() == mondays {
            return;
        }
        let chosen = self.start.get();
        let at = mondays.iter().position(|m| *m == chosen).unwrap_or(0);
        let names: Vec<String> = mondays
            .iter()
            .map(|m| m.format("%A %-d %B").to_string())
            .collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        *self.mondays.borrow_mut() = mondays;
        self.rows
            .start
            .set_model(Some(&gtk::StringList::new(&names)));
        self.rows.start.set_selected(at as u32);
        self.start.set(self.mondays.borrow()[at]);
    }

    fn answers_changed(&self) {
        if matches!(self.status.get(), Status::Failed(_)) {
            self.status.set(Status::Ready);
        }
        self.show_outline();
        self.show_footer();
    }

    fn show_outline(&self) {
        let profile = self.answers();
        let has_event = profile.goal.has_event();
        self.rows.event.set_visible(has_event);
        self.rows.length.set_visible(!has_event);
        if let Some(date) = profile.event_date {
            self.rows
                .event
                .set_subtitle(&date.format("%A %-d %B %Y").to_string());
        }

        let weeks = plan_outline::outline(&profile, self.start.get(), &self.time_off.borrow());
        let fits = weeks.is_ok();
        match weeks {
            Ok(weeks) => {
                let rolling = !has_event && profile.length == Length::Rolling;
                let (title, text) = words::outline(&weeks, rolling);
                self.outline_title.set_label(&title);
                self.outline_text.set_label(&text);
                self.outline.set(&weeks);
            }
            Err(e) => {
                self.outline_title.set_label("No plan from these answers");
                self.outline_text.set_label(&e.to_string());
            }
        }
        self.outline.widget().set_visible(fits);
        self.hint.set_visible(fits);
        let building = self.status.get() == Status::Building;
        self.build_btn.set_sensitive(fits && !building);
    }

    /// Redraw the row under the outline.
    pub fn show_footer(&self) {
        let status = self.status.get();
        let has_draft = self.draft.borrow().is_some();
        let said = footer(status, self.has_key.get(), has_draft);
        self.draft_btn
            .set_visible(has_draft && status != Status::Building);
        self.build_btn.set_visible(said.build.is_some());
        if let Some(text) = said.build {
            self.build_btn.set_label(text);
        }
        self.prefs_btn.set_visible(said.build.is_none());
        self.spinner.set_visible(status == Status::Building);
        self.spinner.set_spinning(status == Status::Building);
        self.footer.set_label(said.text);
        self.footer.set_css_classes(if said.error {
            &["caption", "error"]
        } else {
            &["caption", "dim-label"]
        });
    }

    fn set_status(&self, status: Status) {
        self.status.set(status);
        self.show_outline();
        self.show_footer();
    }

    /// Read the saved answers, the waiting draft and the days away.
    pub fn reload(self: &Rc<Self>) {
        let today = Local::now().date_naive();
        self.refresh_starts(today);
        self.has_key.set(api_key().is_some());
        let builder = Rc::clone(self);
        let pool = self.pool.clone();
        let first = !self.loaded.get();
        crate::ui::spawn_to_main(
            &self.rt_handle,
            async move {
                // As far as the longest plan from the last start on offer.
                let through = today + Duration::weeks(i64::from(MAX_EVENT_WEEK) + 9);
                let time_off: HashSet<NaiveDate> = db::load_time_off_between(
                    &pool,
                    &today.format("%Y-%m-%d").to_string(),
                    &through.format("%Y-%m-%d").to_string(),
                )
                .await?
                .into_iter()
                .map(|t| t.date)
                .collect();
                let saved = match first {
                    true => Some((
                        settings::training_profile(&pool).await?,
                        ai_cache::plan_draft(&pool).await?,
                    )),
                    false => None,
                };
                anyhow::Ok((time_off, saved))
            },
            move |result| match result {
                Ok((time_off, saved)) => {
                    *builder.time_off.borrow_mut() = time_off;
                    if let Some((profile, draft)) = saved.filter(|_| !builder.loaded.replace(true))
                    {
                        if builder.draft.borrow().is_none() {
                            *builder.draft.borrow_mut() = draft;
                        }
                        if let Some(profile) = profile {
                            *builder.saved.borrow_mut() = Some(profile.clone());
                            (builder.links.on_profile)(&profile);
                            builder.set_profile(profile);
                        }
                    }
                    builder.show_outline();
                    builder.show_footer();
                }
                Err(e) => tracing::error!("Could not read the plan builder's answers: {e}"),
            },
        );
    }

    /// Save the answers, unless no plan can be built from them.
    fn save_profile(&self) {
        let profile = self.answers();
        let sound = plan_outline::outline(&profile, self.start.get(), &HashSet::new()).is_ok();
        if !sound || !self.loaded.get() || self.saved.borrow().as_ref() == Some(&profile) {
            return;
        }
        *self.saved.borrow_mut() = Some(profile.clone());
        (self.links.on_profile)(&profile);
        crate::ui::spawn_write(
            &self.rt_handle,
            &self.pool,
            "the training profile",
            |pool| async move { settings::set_training_profile(&pool, &profile).await },
        );
    }

    /// Ask the coach. The one thing here that uses the rider's key.
    fn build(self: &Rc<Self>) {
        let Some(api_key) = api_key() else {
            self.has_key.set(false);
            self.show_footer();
            return;
        };
        if self.status.get() == Status::Building {
            return;
        }
        self.save_profile();
        self.set_status(Status::Building);

        // Everything held behind a non-Send Rc is read here, on the main
        // thread, before any of it crosses to the runtime.
        let pool = self.pool.clone();
        let athlete = self.athlete.borrow().clone();
        let library: Vec<Workout> = (*self.workouts).clone();
        let profile = self.answers();
        let start = self.start.get();
        let builder = Rc::clone(self);
        crate::ui::spawn_to_main(
            &self.rt_handle,
            async move { ask_coach(&pool, &api_key, athlete, library, profile, start).await },
            move |result| builder.finish(result),
        );
    }

    /// Take the coach's answer.
    fn finish(&self, result: Result<PlanDraft, AiFailure>) {
        let draft = match result {
            Ok(draft) => draft,
            Err(failure) => {
                self.set_status(Status::Failed(failure));
                if !self.page.is_mapped() {
                    self.toast("The coach could not build a plan. Nothing was changed.");
                }
                return;
            }
        };
        let to_save = draft.clone();
        crate::ui::spawn_write(
            &self.rt_handle,
            &self.pool,
            "the plan draft",
            |pool| async move { ai_cache::save_plan_draft(&pool, Some(&to_save)).await },
        );
        *self.draft.borrow_mut() = Some(draft);
        self.set_status(Status::Ready);
        if self.page.is_mapped() {
            (self.links.show_draft)();
        } else {
            self.toast("Your draft is ready. Open it from New Plan.");
        }
    }

    fn toast(&self, text: &str) {
        (self.on_toast)(adw::Toast::builder().title(text).timeout(6).build());
    }
}

/// Read the rider's history, ask the coach for a plan, and read the answer.
async fn ask_coach(
    pool: &SqlitePool,
    api_key: &str,
    athlete: AthleteProfile,
    library: Vec<Workout>,
    profile: TrainingProfile,
    start_monday: NaiveDate,
) -> Result<PlanDraft, AiFailure> {
    let today = Local::now().date_naive();
    let num_weeks = profile
        .weeks(start_monday)
        .map_err(|_| AiFailure::Request)?;
    // Time off is read as far as the plan can reach.
    let through = start_monday + Duration::weeks(i64::from(num_weeks.unwrap_or(ROLLING_WEEKS)));
    let data = load_program_prompt_data(pool, today, through)
        .await
        .map_err(|e| {
            tracing::error!("Could not read training history to plan: {e}");
            AiFailure::DataUnavailable
        })?;
    let metrics = compute_load_metrics(
        &data.records,
        &data.intervals_pairs,
        athlete.ftp_watts,
        today,
    );
    let ctx = ProgramContext {
        athlete,
        ctl: metrics.ctl,
        tsb: metrics.tsb(),
        goals: data.goals,
        athlete_context: data.athlete_ctx,
        // Only the library: a workout from Intervals.icu cannot go on the
        // calendar, so a plan naming one would have a hole in it.
        workout_options: workouts_as_options(&library, &[]),
        training_days: profile
            .training_days
            .iter()
            .map(|d| weekday_name(*d).to_string())
            .collect(),
        num_weeks,
        start_monday,
        time_off: data.time_off.iter().map(|t| t.date).collect(),
        profile: Some(profile.clone()),
    };
    let reply = design_program(api_key, &build_program_prompt(&ctx))
        .await
        .map_err(|e| {
            tracing::error!("Building a plan failed: {e}");
            AiFailure::from(&e)
        })?;
    PlanDraft::from_reply(&reply, &profile, start_monday, &library).ok_or_else(|| {
        tracing::error!("The coach's reply held no sessions that could be read");
        AiFailure::Request
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole build against a copy of a real database, which keeps the draft
    /// so that it can be looked at in the app.
    #[tokio::test]
    #[ignore = "makes a billed call to the Claude API with the rider's key"]
    async fn live_build_keeps_a_draft() {
        // Never the rider's own database.
        std::env::var("CYCLE_DATA_HOME").expect("CYCLE_DATA_HOME names a copy");
        let pool = db::open().await.unwrap();
        let waiting = ai_cache::plan_draft(&pool).await.unwrap();
        assert!(waiting.is_none(), "a draft is waiting already");
        let athlete = db::load_or_create_athlete(&pool).await.unwrap();
        let library = db::load_workouts(&pool).await.unwrap();
        let profile = settings::training_profile(&pool)
            .await
            .unwrap()
            .unwrap_or_default();
        let today = Local::now().date_naive();
        let start = words::start_mondays(today)[0];

        let key = crate::ai::coach::tests::live_key();
        let asked = profile.clone();
        let draft = ask_coach(&pool, &key, athlete, library.clone(), asked, start)
            .await
            .unwrap();
        println!("{}", draft.to_json().unwrap());
        ai_cache::save_plan_draft(&pool, Some(&draft))
            .await
            .unwrap();

        let settled = draft.settle(&library, &HashSet::new(), today);
        for (at, date) in &settled.sessions {
            let w = &library[*at];
            println!("{} {} {:.0}", date.format("%F %a"), w.name, w.tss);
        }
        assert_eq!(settled.unknown, Vec::<String>::new());
        let weeks = plan_outline::outline(&profile, start, &HashSet::new()).unwrap();
        let rides: usize = weeks.iter().map(plan_outline::OutlineWeek::rides).sum();
        assert_eq!(settled.sessions.len(), rides, "as many as the outline drew");
        let days = &profile.training_days;
        let on_days = settled
            .sessions
            .iter()
            .all(|(_, d)| days.contains(&d.weekday()));
        assert!(on_days, "only on the training days");
    }

    #[test]
    fn should_say_what_a_build_costs_before_it_is_pressed() {
        let ready = footer(Status::Ready, true, false);
        assert_eq!(ready.build, Some("Build Plan"));
        assert_eq!(ready.text, "Uses your AI key once");
        let again = footer(Status::Ready, true, true);
        assert!(again.text.contains("once more"), "{again:?}");
    }

    #[test]
    fn should_offer_preferences_instead_of_a_build_without_a_key() {
        for status in [Status::Ready, Status::Failed(AiFailure::Request)] {
            assert_eq!(footer(status, false, false).build, None);
        }
        // A key taken out of Preferences mid-build does not stop the build.
        assert!(footer(Status::Building, false, false).build.is_some());
    }

    #[test]
    fn should_tell_a_refusal_from_a_failure() {
        let said = |f| footer(Status::Failed(f), true, false);
        assert!(said(AiFailure::Declined).text.contains("declined"));
        assert!(said(AiFailure::Request).text.contains("could not build"));
        assert!(said(AiFailure::DataUnavailable)
            .text
            .contains("was not asked"));
        for f in [AiFailure::Declined, AiFailure::Request] {
            assert!(said(f).error);
            assert_eq!(said(f).build, Some("Try Again"));
        }
    }
}
