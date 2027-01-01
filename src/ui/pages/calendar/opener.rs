//! Opening a planned session's dialog, from any page that lists one.
//!
//! The Calendar has the whole day loaded when a session is pressed; the plan
//! page has only the session. Both go through [`SessionOpener`], so the dialog
//! says the same about a day wherever it was opened from.

use adw::prelude::*;
use chrono::NaiveDate;
use sqlx::SqlitePool;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::detail::{ride_opener, OpenRide};
use super::marks::{EntryMark, ProgramOverlay};
use crate::data::athlete::AthleteProfile;
use crate::data::calendar::CalendarEvent;
use crate::data::db::{self, CalendarEntry};
use crate::data::workout::Workout;
use crate::training::matching::{rides_on, DayRide};
use crate::ui::{ReloadHolder, StartRouteHolder};

/// What a page lends the session dialog: where to read and write, how to start
/// a ride, and what to redraw afterwards.
#[derive(Clone)]
pub struct SessionOpener {
    pub pool: SqlitePool,
    pub rt_handle: tokio::runtime::Handle,
    pub workouts: Rc<Vec<Workout>>,
    pub athlete: Rc<RefCell<AthleteProfile>>,
    pub on_start_workout: Rc<dyn Fn(Workout)>,
    pub on_start_route: StartRouteHolder,
    pub on_toast: Rc<dyn Fn(adw::Toast)>,
    /// Redraws the page the dialog was opened from.
    pub reload: ReloadHolder,
    /// A day is being read, so a second press must not open a second dialog.
    pub busy: Rc<Cell<bool>>,
}

/// What was ridden on a day, and how to open one of those rides.
#[derive(Clone)]
pub struct RiddenDay {
    pub rides: Vec<DayRide>,
    pub open_ride: OpenRide,
}

impl SessionOpener {
    /// The rides among a day's events.
    pub fn day(&self, date: NaiveDate, events: &[&CalendarEvent]) -> RiddenDay {
        let (ftp, weight_kg) = {
            let athlete = self.athlete.borrow();
            (athlete.ftp_watts, athlete.weight_kg)
        };
        RiddenDay {
            rides: rides_on(date, events.iter().copied(), ftp),
            open_ride: ride_opener(
                events,
                self.pool.clone(),
                self.rt_handle.clone(),
                Rc::clone(&self.reload),
                ftp,
                weight_kg,
            ),
        }
    }

    /// Open the dialog for a session whose day is already loaded.
    pub fn show(
        &self,
        parent: &impl IsA<gtk::Widget>,
        entry: &CalendarEntry,
        mark: EntryMark,
        day: RiddenDay,
    ) {
        super::dialogs::show_workout_detail_dialog(parent, entry, self, mark, day);
    }

    /// Read a session and its day, then open the dialog.
    pub fn load_and_show(&self, parent: &gtk::Widget, entry_id: i64, overlay: ProgramOverlay) {
        if self.busy.replace(true) {
            return;
        }
        let pool = self.pool.clone();
        let opener = self.clone();
        let parent = parent.downgrade();
        crate::ui::spawn_to_main(
            &self.rt_handle,
            async move { load_session_day(&pool, entry_id).await },
            move |result| {
                opener.busy.set(false);
                let problem = match result {
                    Ok(Some((entry, date, events))) => {
                        if let Some(parent) = parent.upgrade() {
                            let events: Vec<&CalendarEvent> = events.iter().collect();
                            let day = opener.day(date, &events);
                            opener.show(&parent, &entry, overlay.mark(&entry), day);
                        }
                        return;
                    }
                    Ok(None) => "That session is no longer on your calendar",
                    Err(e) => {
                        tracing::error!("Could not load session {entry_id}: {e}");
                        "Could not open that session"
                    }
                };
                (opener.on_toast)(adw::Toast::builder().title(problem).timeout(5).build());
                crate::ui::call_reload(&opener.reload);
            },
        );
    }
}

/// A planned session, the day it is on now, and everything else on that day.
/// `None` when the session has been removed.
async fn load_session_day(
    pool: &SqlitePool,
    entry_id: i64,
) -> anyhow::Result<Option<(CalendarEntry, NaiveDate, Vec<CalendarEvent>)>> {
    let Some(entry) = db::load_calendar_entry_by_id(pool, entry_id).await? else {
        return Ok(None);
    };
    let date = entry
        .date()
        .ok_or_else(|| anyhow::anyhow!("its date cannot be read"))?;
    let events = load_events(pool, date, date).await?;
    Ok(Some((entry, date, events)))
}

/// Everything on the calendar from `start` to `end`, both included.
pub(super) async fn load_events(
    pool: &SqlitePool,
    start: NaiveDate,
    end: NaiveDate,
) -> anyhow::Result<Vec<CalendarEvent>> {
    let start_s = start.format("%Y-%m-%d").to_string();
    let end_s = end.format("%Y-%m-%d").to_string();

    let entries = db::load_calendar_entries_between(pool, &start_s, &end_s).await?;
    let sessions = db::load_sessions_for_dates(pool, start, end).await?;
    // Unlinked, so a ride recorded here and then uploaded is not listed twice.
    let activities = db::load_unlinked_intervals_activities_between(pool, &start_s, &end_s).await?;
    let time_off = db::load_time_off_between(pool, &start_s, &end_s).await?;

    let mut events: Vec<CalendarEvent> = Vec::new();
    events.extend(entries.into_iter().map(CalendarEvent::Scheduled));
    events.extend(sessions.into_iter().map(|record| {
        let name = record.workout_name.clone();
        CalendarEvent::Session(record, name)
    }));
    events.extend(activities.into_iter().map(CalendarEvent::IcuActivity));
    events.extend(time_off.into_iter().map(CalendarEvent::TimeOff));
    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 1, d).expect("valid test date")
    }

    /// A planned workout on 4 January, with its entry's id.
    async fn planned() -> (SqlitePool, i64) {
        let pool = db::testing::test_pool().await;
        let workout = db::save_workout(&pool, &db::testing::sample_workout())
            .await
            .expect("a workout");
        db::schedule_workout(&pool, workout, "2027-01-04", None)
            .await
            .expect("a session");
        let entries = db::load_calendar_entries_between(&pool, "2027-01-04", "2027-01-04")
            .await
            .expect("the day");
        (pool, entries[0].id)
    }

    #[tokio::test]
    async fn should_load_a_session_with_only_its_own_day() {
        let (pool, id) = planned().await;
        for day in [3, 4, 5] {
            db::save_time_off(&pool, date(day), "away").await.unwrap();
        }
        let (entry, on, events) = load_session_day(&pool, id).await.unwrap().unwrap();
        assert_eq!((entry.id, on), (id, date(4)));
        assert_eq!(events.len(), 2, "the session and that day's time off");
        assert!(events.iter().all(|e| e.date() == Some(date(4))));
    }

    #[tokio::test]
    async fn should_read_the_day_a_moved_session_is_on_now() {
        let (pool, id) = planned().await;
        db::reschedule_entry(&pool, id, "2027-01-06").await.unwrap();
        let (_, on, events) = load_session_day(&pool, id).await.unwrap().unwrap();
        assert_eq!(on, date(6));
        assert_eq!(events.len(), 1);
    }

    #[tokio::test]
    async fn should_find_nothing_when_the_session_was_removed() {
        let (pool, id) = planned().await;
        db::delete_calendar_entry_by_id(&pool, id).await.unwrap();
        assert!(load_session_day(&pool, id).await.unwrap().is_none());
    }
}
