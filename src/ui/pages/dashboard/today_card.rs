//! Today: the session offered first, with the buttons that act on it.

use adw::prelude::*;
use gtk::glib;
use std::cell::RefCell;
use std::rc::Rc;

use super::day::DayData;
use super::section;
use crate::data::workout::{Workout, WorkoutCategory};
use crate::training::program::{Adjustment, CoachVerdict};
use crate::training::today::{Choice, Session, Source};
use crate::ui::widgets::workout_graph::WorkoutGraph;

/// What the button beside Start does.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Put the workout on today's calendar, in place of the one named if there is one.
    Schedule {
        workout_id: i64,
        instead_of: Option<i64>,
    },
    /// Make the program's own change to today's session.
    Adjust(Adjustment),
    /// Take today's workout off the calendar.
    Remove {
        workout_id: i64,
    },
    SeePlan,
    OpenCalendar,
}

impl Action {
    fn label(&self) -> &'static str {
        match self {
            Self::Schedule {
                instead_of: None, ..
            } => "Schedule",
            Self::Schedule { .. } => "Replace Planned",
            Self::Adjust(_) => "Update Plan",
            Self::Remove { .. } => "Remove from Calendar",
            Self::SeePlan => "See Plan",
            Self::OpenCalendar => "Open Calendar",
        }
    }

    fn tooltip(&self) -> String {
        match self {
            Self::Schedule {
                instead_of: None, ..
            } => "Add this workout to today’s calendar".into(),
            Self::Schedule { .. } => {
                "Put this workout on today’s calendar instead of the planned one".into()
            }
            Self::Adjust(a) => format!(
                "Change today’s session from {} to {}",
                a.from_name, a.to_name
            ),
            Self::Remove { .. } => "Take today’s workout off the calendar".into(),
            Self::SeePlan => "Open your plan".into(),
            Self::OpenCalendar => "Open the calendar to plan a workout".into(),
        }
    }
}

/// What the card shows, decided without a widget in sight.
#[derive(Debug, Clone)]
struct Card {
    title: String,
    detail: String,
    workout: Option<Workout>,
    done: bool,
    action: Option<Action>,
}

/// Length, load and kind, as on the other pages.
fn meta(w: &Workout) -> String {
    let mut text = format!(
        "{} min, TSS {:.0}, {}",
        w.duration_secs / 60,
        w.tss,
        w.category.label()
    );
    let description = w.description.trim();
    if !description.is_empty() {
        text.push('\n');
        text.push_str(description);
    }
    text
}

fn card(day: &DayData, choice: Option<&Choice>) -> Card {
    let planned = day.entry.as_ref().filter(|e| !e.completed);
    let Some(choice) = choice else {
        return match day.entry.as_ref().filter(|e| e.completed) {
            Some(entry) => Card {
                title: entry.workout.name.clone(),
                detail: meta(&entry.workout),
                workout: Some(entry.workout.clone()),
                done: true,
                action: None,
            },
            None => Card {
                title: "Done for today".into(),
                detail: "You have already trained today.".into(),
                workout: None,
                done: true,
                action: None,
            },
        };
    };
    let in_program = day.in_program();
    match &choice.first {
        Session::Ride(workout) => Card {
            title: workout.name.clone(),
            detail: meta(workout),
            workout: Some(workout.clone()),
            done: false,
            action: match (&choice.adjustment, choice.source) {
                (Some(adjustment), _) => Some(Action::Adjust(adjustment.clone())),
                (None, Source::Coach) => Some(Action::Schedule {
                    workout_id: workout.id,
                    instead_of: planned.map(|e| e.workout.id),
                }),
                // On the calendar already. A program that cannot ease it is still where the
                // rider can see why.
                (None, _) if in_program && day.verdict() == CoachVerdict::Ease => {
                    Some(Action::SeePlan)
                }
                (None, _) => None,
            },
        },
        Session::Rest => Card {
            title: "Rest".into(),
            detail: match (choice.source, planned) {
                (Source::Coach, Some(e)) => format!("{} is planned for today.", e.workout.name),
                (Source::NothingPlanned, _) => "Nothing is planned for today.".into(),
                (Source::RestDay, _) => "Your plan has nothing on today.".into(),
                (Source::TimeOff, _) => "Today is marked as time off.".into(),
                _ => "No ride today.".into(),
            },
            workout: None,
            done: false,
            action: match (choice.source, planned) {
                // The program is counting on its session, so it is not deleted behind its back.
                (Source::Coach | Source::RestDay, _) if in_program => Some(Action::SeePlan),
                (Source::Coach, Some(e)) => Some(Action::Remove {
                    workout_id: e.workout.id,
                }),
                _ => Some(Action::OpenCalendar),
            },
        },
    }
}

pub struct TodayCard {
    root: gtk::Box,
    source: gtk::Label,
    graph: WorkoutGraph,
    title: gtk::Label,
    detail: gtk::Label,
    done: gtk::Box,
    action_btn: gtk::Button,
    start_btn: gtk::Button,
    shown: RefCell<Option<Card>>,
}

impl TodayCard {
    pub fn new(
        on_start: Rc<dyn Fn(Workout)>,
        on_action: impl Fn(Action, &gtk::Button) + 'static,
    ) -> Rc<Self> {
        let (root, source) = section("Today");
        let graph = WorkoutGraph::new(
            &Workout::from_segments("", "", WorkoutCategory::Custom, vec![]),
            1,
        );
        graph.widget().set_content_height(72);
        let title = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["title-3"])
            .build();
        let detail = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["caption"])
            .build();
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        text.append(&title);
        text.append(&detail);

        let done = gtk::Box::builder()
            .spacing(6)
            .valign(gtk::Align::Center)
            .build();
        done.append(
            &gtk::Image::builder()
                .icon_name("object-select-symbolic")
                .css_classes(["success"])
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build(),
        );
        done.append(
            &gtk::Label::builder()
                .label("Completed")
                .css_classes(["success", "caption-heading"])
                .build(),
        );
        let action_btn = gtk::Button::builder()
            .css_classes(["pill"])
            .valign(gtk::Align::Center)
            .build();
        let start_btn = gtk::Button::builder()
            .label("Start")
            .css_classes(["suggested-action", "pill"])
            .valign(gtk::Align::Center)
            .tooltip_text("Start this workout now")
            .build();

        let row = gtk::Box::builder().spacing(12).build();
        row.append(&text);
        row.append(&done);
        row.append(&action_btn);
        row.append(&start_btn);
        let content = super::card_content(12);
        content.append(graph.widget());
        content.append(&row);
        root.append(&super::card(&content));

        let card = Rc::new(Self {
            root,
            source,
            graph,
            title,
            detail,
            done,
            action_btn,
            start_btn,
            shown: RefCell::new(None),
        });
        // Weak in both: the card owns the buttons. Each clones what it needs out of the cell
        // first, because what it calls redraws this card.
        card.start_btn.connect_clicked(glib::clone!(
            #[weak]
            card,
            move |_| {
                let workout = card.shown.borrow().as_ref().and_then(|c| c.workout.clone());
                if let Some(workout) = workout {
                    on_start(workout);
                }
            }
        ));
        card.action_btn.connect_clicked(glib::clone!(
            #[weak]
            card,
            move |button| {
                let action = card.shown.borrow().as_ref().and_then(|c| c.action.clone());
                if let Some(action) = action {
                    on_action(action, button);
                }
            }
        ));
        card
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    pub fn set(&self, day: &DayData, choice: Option<&Choice>, ftp_watts: u32) {
        let next = card(day, choice);
        let source = choice.map(|c| c.source);
        self.source.set_label(source.map_or("", |s| s.label()));
        self.source
            .set_css_classes(super::form::source_classes(source));
        self.graph.widget().set_visible(next.workout.is_some());
        if let Some(workout) = &next.workout {
            self.graph.set_ftp(ftp_watts);
            self.graph.set_workout(workout);
        }
        self.title.set_label(&next.title);
        self.detail.set_label(&next.detail);
        self.done.set_visible(next.done);
        self.start_btn
            .set_visible(next.workout.is_some() && !next.done);
        self.action_btn.set_visible(next.action.is_some());
        self.action_btn.set_sensitive(true);
        if let Some(action) = &next.action {
            self.action_btn.set_label(action.label());
            self.action_btn.set_tooltip_text(Some(&action.tooltip()));
            if matches!(action, Action::Remove { .. }) {
                self.action_btn.add_css_class("destructive-action");
            } else {
                self.action_btn.remove_css_class("destructive-action");
            }
        }
        *self.shown.borrow_mut() = Some(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::brief::{DailyBrief, BRIEF_VERSION};
    use crate::data::db::testing::{sample_workout, test_pool};
    use crate::data::{ai_cache, db};
    use crate::ui::pages::dashboard::day::load_day;
    use chrono::NaiveDate;
    use sqlx::SqlitePool;

    const DAY: &str = "2026-08-12";

    async fn pool() -> (SqlitePool, i64, i64) {
        let pool = test_pool().await;
        for sql in ["DELETE FROM calendar_entries", "DELETE FROM workouts"] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        let mut ids = Vec::new();
        for (name, category) in [
            ("Easy", WorkoutCategory::Endurance),
            ("Hard", WorkoutCategory::Threshold),
        ] {
            let mut workout = sample_workout();
            workout.name = name.into();
            workout.category = category;
            ids.push(db::save_workout(&pool, &workout).await.unwrap());
        }
        (pool, ids[0], ids[1])
    }

    async fn say(pool: &SqlitePool, verdict: CoachVerdict, pick: Option<&str>) {
        let brief = DailyBrief {
            version: BRIEF_VERSION,
            written_for: DAY.into(),
            verdict,
            recommended_workout: pick.map(str::to_string),
            ..Default::default()
        };
        ai_cache::save_daily_brief(pool, &brief).await.unwrap();
    }

    async fn shown(pool: &SqlitePool) -> Card {
        let date = DAY.parse::<NaiveDate>().unwrap();
        let day = load_day(pool, date).await.unwrap();
        card(&day, day.choice(250).as_ref())
    }

    #[tokio::test]
    async fn should_schedule_a_pick_and_replace_only_what_was_planned() {
        let (pool, easy, hard) = pool().await;
        say(&pool, CoachVerdict::Ease, Some("Easy")).await;
        let pick = |instead_of| {
            Some(Action::Schedule {
                workout_id: easy,
                instead_of,
            })
        };
        assert_eq!(shown(&pool).await.action, pick(None));
        db::schedule_workout(&pool, hard, DAY, None).await.unwrap();
        let card = shown(&pool).await;
        assert_eq!(
            (card.title.as_str(), card.action),
            ("Easy", pick(Some(hard)))
        );
    }

    #[tokio::test]
    async fn should_offer_nothing_but_start_for_a_planned_workout() {
        let (pool, _, hard) = pool().await;
        let entry = db::schedule_workout(&pool, hard, DAY, None).await.unwrap();
        let card = shown(&pool).await;
        assert!(card.workout.is_some() && !card.done);
        assert_eq!(card.action, None);

        db::set_entry_completed(&pool, entry, true).await.unwrap();
        let card = shown(&pool).await;
        assert!(card.done);
        assert_eq!(card.title, "Hard");
    }

    #[tokio::test]
    async fn should_never_offer_to_delete_a_programs_session() {
        let (pool, _, hard) = pool().await;
        db::schedule_workout(&pool, hard, DAY, None).await.unwrap();
        say(&pool, CoachVerdict::Rest, None).await;
        assert_eq!(
            shown(&pool).await.action,
            Some(Action::Remove { workout_id: hard })
        );

        sqlx::query("DELETE FROM calendar_entries")
            .execute(&pool)
            .await
            .unwrap();
        let monday = NaiveDate::from_ymd_opt(2026, 8, 10).expect("hardcoded valid date");
        let program = db::save_program(
            &pool,
            monday,
            4,
            "wednesday",
            crate::training::program::Cycle::default(),
        )
        .await
        .unwrap();
        db::schedule_workout(&pool, hard, DAY, Some(program))
            .await
            .unwrap();
        let card = shown(&pool).await;
        assert_eq!(card.action, Some(Action::SeePlan));
        assert_eq!(card.detail, "Hard is planned for today.");

        // Left over from a plan that has ended, with the next one starting on Monday: the
        // Plan page shows that one, and today's session is not in it.
        sqlx::query("UPDATE programs SET start_monday = '2026-08-17'")
            .execute(&pool)
            .await
            .unwrap();
        assert!(matches!(
            shown(&pool).await.action,
            Some(Action::Remove { .. })
        ));
        sqlx::query("UPDATE programs SET start_monday = '2026-08-10'")
            .execute(&pool)
            .await
            .unwrap();

        // Told to ease, but with nothing lighter to offer.
        say(&pool, CoachVerdict::Ease, None).await;
        let card = shown(&pool).await;
        assert_eq!(
            (card.title.as_str(), card.action),
            ("Hard", Some(Action::SeePlan))
        );
        // With one, the button makes the program's own change.
        let mut sweet = sample_workout();
        sweet.name = "Sweet".into();
        sweet.category = WorkoutCategory::SweetSpot;
        sweet.tss = 30.0;
        db::save_workout(&pool, &sweet).await.unwrap();
        let card = shown(&pool).await;
        assert!(matches!(card.action, Some(Action::Adjust(_))), "{card:?}");
        assert_eq!(card.title, "Sweet");
    }

    #[tokio::test]
    async fn should_lead_to_the_calendar_from_an_empty_day() {
        let (pool, ..) = pool().await;
        let card = shown(&pool).await;
        assert_eq!(card.action, Some(Action::OpenCalendar));
        assert!(card.workout.is_none());
    }
}
