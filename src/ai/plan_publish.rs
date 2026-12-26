//! Publishing the rider's planned workouts to their Intervals.icu calendar.
//!
//! One-way and display-only: the calendar in this app stays the plan, and Intervals.icu
//! is a window onto it that opens on a phone. Nothing is read back.
//!
//! The work is split so that everything except the network round trip is plain data:
//!
//! 1. [`desired_events`] turns the coming weeks of the local calendar into
//!    [`PlannedEvent`]s.
//! 2. [`plan_sync`] compares those with what Intervals.icu already holds and says what
//!    to create, update and delete. It does not rely on the server's own upsert: it
//!    matches on `external_id` itself, so a duplicate can't appear whatever the server
//!    decides "the same app" means.
//! 3. [`publish`] runs the plan against the API ([`super::intervals`]).
//!
//! Only events whose `external_id` starts with [`EXTERNAL_PREFIX`] are ever touched.
//! Anything the rider put in that calendar by hand is left alone.

use anyhow::Result;
use chrono::{Duration, NaiveDate};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::time::{Duration as StdDuration, Instant};

use crate::data::db::{self, CalendarEntry, ScheduledItem};
use crate::data::keystore;
use crate::data::settings;
use crate::data::workout::{Segment, Workout};

/// Marks the events this app owns on Intervals.icu.
pub const EXTERNAL_PREFIX: &str = "cycle-";

/// How far ahead of today the calendar is published.
pub const PUBLISH_DAYS: i64 = 60;

/// How far back [`publish`] looks for events it published earlier.
const HISTORY_DAYS: i64 = 30;

/// How often the calendar is compared even when nothing here changed, which puts back
/// an event the rider deleted on the Intervals.icu side.
const REFRESH_EVERY: StdDuration = StdDuration::from_secs(6 * 60 * 60);

/// How long to leave Intervals.icu alone after a failed pass.
const RETRY_AFTER: StdDuration = StdDuration::from_secs(10 * 60);

/// How often the local plan is checked for changes. Cheap: it reads the local database.
const CHECK_EVERY: StdDuration = StdDuration::from_secs(60);

/// One planned day as Intervals.icu should show it.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedEvent {
    /// `cycle-<calendar entry id>`.
    pub external_id: String,
    pub date: NaiveDate,
    pub name: String,
    /// Intervals.icu's workout text for a workout; a plain note for a route.
    pub description: String,
    /// Only sent for a route. For a workout Intervals.icu works the time out of the steps.
    pub moving_time_secs: Option<u32>,
}

/// An event already on Intervals.icu, as far as the comparison needs it.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteEvent {
    pub id: i64,
    pub external_id: Option<String>,
    pub date: Option<NaiveDate>,
    pub name: String,
    pub description: String,
}

/// One change to make on Intervals.icu.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Create(PlannedEvent),
    Update { remote_id: i64, event: PlannedEvent },
    Delete { remote_id: i64 },
}

/// What a [`publish`] pass did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PublishReport {
    pub created: usize,
    pub updated: usize,
    pub deleted: usize,
}

// ── Workout text ─────────────────────────────────────────────────────────────

/// A step label Intervals.icu's text parser can't mistake for part of the step.
///
/// The label sits in front of the duration, so digits and `%` in it could be read as
/// the step's own numbers. Keep letters, spaces and hyphens only.
fn clean_label(label: &str) -> String {
    let kept: String = label
        .chars()
        .filter(|c| c.is_alphabetic() || *c == ' ' || *c == '-')
        .collect();
    kept.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches('-')
        .trim()
        .chars()
        .take(40)
        .collect()
}

/// `90` → `1m30s`, `600` → `10m`, `45` → `45s`.
fn format_duration(secs: u32) -> String {
    let (m, s) = (secs / 60, secs % 60);
    match (m, s) {
        (0, s) => format!("{s}s"),
        (m, 0) => format!("{m}m"),
        (m, s) => format!("{m}m{s}s"),
    }
}

/// One `- …` line of Intervals.icu's workout text. Power is a percentage of FTP, which
/// is what the library stores and what Intervals.icu assumes for a ride.
fn step_line(seg: &Segment) -> String {
    let low = seg.power_low_pct.round() as i32;
    let high = seg.power_high_pct.round() as i32;
    let mut line = String::from("-");
    if let Some(label) = seg.label.as_deref().map(clean_label) {
        if !label.is_empty() {
            line.push(' ');
            line.push_str(&label);
        }
    }
    line.push(' ');
    line.push_str(&format_duration(seg.duration_secs));
    if low == high {
        line.push_str(&format!(" {low}%"));
    } else {
        line.push_str(&format!(" ramp {low}-{high}%"));
    }
    if let Some(rpm) = seg.cadence_target.filter(|r| *r > 0) {
        line.push_str(&format!(" {rpm}rpm"));
    }
    line
}

/// `3600` → `1h00`, `2700` → `45 min`.
fn human_duration(secs: u32) -> String {
    let mins = secs / 60;
    if mins >= 60 {
        format!("{}h{:02}", mins / 60, mins % 60)
    } else {
        format!("{mins} min")
    }
}

/// `1h00 · TSS 60`: the one line to read before the steps. `None` for a workout with no
/// length, and no TSS when the library holds none.
fn summary_line(workout: &Workout) -> Option<String> {
    if workout.duration_secs == 0 {
        return None;
    }
    let time = human_duration(workout.duration_secs);
    Some(if workout.tss > 0.0 {
        format!("{time} · TSS {:.0}", workout.tss)
    } else {
        time
    })
}

/// A workout as Intervals.icu's workout text: a summary line and the workout's own note,
/// then one line per step. A blank line keeps them from being read as a step.
pub fn describe_workout(workout: &Workout) -> String {
    let steps: Vec<String> = workout
        .segments
        .iter()
        .filter(|s| s.duration_secs > 0)
        .map(step_line)
        .collect();
    let note = workout.description.trim();
    let mut head: Vec<String> = Vec::new();
    head.extend(summary_line(workout));
    if !note.is_empty() {
        head.push(note.to_string());
    }
    let head = head.join("\n");
    match (head.is_empty(), steps.is_empty()) {
        (true, _) => steps.join("\n"),
        (false, true) => head,
        (false, false) => format!("{head}\n\n{}", steps.join("\n")),
    }
}

fn describe_route(name: &str, duration_secs: u32, tss: f32) -> String {
    let time = human_duration(duration_secs);
    format!("GPX route: {name}. About {time}, around {tss:.0} TSS. Ridden in Tour du Salon.")
}

// ── Local side ───────────────────────────────────────────────────────────────

/// The external id an entry is published under.
pub fn external_id(entry_id: i64) -> String {
    format!("{EXTERNAL_PREFIX}{entry_id}")
}

/// The events to publish for `entries`: the ones still to ride, from `today` on.
///
/// `workouts` is looked up by library id; an entry whose workout has been deleted from
/// the library is left out, which also removes it from Intervals.icu.
pub fn events_for(
    entries: &[CalendarEntry],
    workouts: &HashMap<i64, Workout>,
    today: NaiveDate,
) -> Vec<PlannedEvent> {
    let mut events: Vec<PlannedEvent> = entries
        .iter()
        .filter(|e| !e.completed)
        .filter_map(|e| {
            let date = e.date().filter(|d| *d >= today)?;
            let (name, description, moving_time_secs) = match &e.item {
                ScheduledItem::Workout { id, name } => {
                    let workout = workouts.get(id)?;
                    (name.clone(), describe_workout(workout), None)
                }
                ScheduledItem::Route { name, .. } => (
                    name.clone(),
                    describe_route(name, e.duration_secs, e.tss),
                    Some(e.duration_secs).filter(|s| *s > 0),
                ),
            };
            Some(PlannedEvent {
                external_id: external_id(e.id),
                date,
                name,
                description,
                moving_time_secs,
            })
        })
        .collect();
    events.sort_by(|a, b| (a.date, &a.external_id).cmp(&(b.date, &b.external_id)));
    events
}

/// The external ids of the entries already ridden. What was published for them stays on
/// Intervals.icu as it is — see [`plan_sync`].
pub fn ridden_ids(entries: &[CalendarEntry]) -> HashSet<String> {
    entries
        .iter()
        .filter(|e| e.completed)
        .map(|e| external_id(e.id))
        .collect()
}

/// Read the coming weeks from the database: the events to publish, and [`ridden_ids`].
pub async fn desired_events(
    pool: &SqlitePool,
    today: NaiveDate,
) -> Result<(Vec<PlannedEvent>, HashSet<String>)> {
    let first = today.format("%Y-%m-%d").to_string();
    let last = (today + Duration::days(PUBLISH_DAYS))
        .format("%Y-%m-%d")
        .to_string();
    let entries = db::load_calendar_entries_between(pool, &first, &last).await?;
    let workouts: HashMap<i64, Workout> = db::load_workouts(pool)
        .await?
        .into_iter()
        .map(|w| (w.id, w))
        .collect();
    Ok((events_for(&entries, &workouts, today), ridden_ids(&entries)))
}

/// A short value that changes when what would be published changes, so the caller can
/// skip the network when nothing has. Only compared within one run of the app.
pub fn fingerprint(events: &[PlannedEvent]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for e in events {
        e.external_id.hash(&mut h);
        e.date.hash(&mut h);
        e.name.hash(&mut h);
        e.description.hash(&mut h);
        e.moving_time_secs.hash(&mut h);
    }
    h.finish()
}

// ── Comparison ───────────────────────────────────────────────────────────────

/// What to do on Intervals.icu so that it shows `desired`.
///
/// `remote` may hold anything in that calendar; only events carrying
/// [`EXTERNAL_PREFIX`] are considered, and the rest are never deleted or changed. If
/// the same external id appears twice remotely (a leftover from an earlier failed
/// pass), the first is kept and the others deleted.
///
/// An event in `ridden` is no longer to be published, but it was done rather than dropped:
/// it stays, so the calendar shows the workouts ridden as well as the ones missed.
///
/// A published event dated before `today` is history, not plan: it is left on the
/// calendar even though the local plan no longer lists it. It can still be updated if
/// its entry is moved to a later day.
pub fn plan_sync(
    desired: &[PlannedEvent],
    ridden: &HashSet<String>,
    remote: &[RemoteEvent],
    today: NaiveDate,
) -> Vec<Action> {
    let mut actions = Vec::new();
    let mut ours: HashMap<&str, &RemoteEvent> = HashMap::new();
    for r in remote {
        let Some(ext) = r.external_id.as_deref() else {
            continue;
        };
        if !ext.starts_with(EXTERNAL_PREFIX) {
            continue;
        }
        if ours.contains_key(ext) {
            actions.push(Action::Delete { remote_id: r.id });
        } else {
            ours.insert(ext, r);
        }
    }

    for event in desired {
        match ours.remove(event.external_id.as_str()) {
            None => actions.push(Action::Create(event.clone())),
            Some(r) => {
                let same = r.date == Some(event.date)
                    && r.name == event.name
                    && r.description.trim() == event.description.trim();
                if !same {
                    actions.push(Action::Update {
                        remote_id: r.id,
                        event: event.clone(),
                    });
                }
            }
        }
    }

    // What is left was published earlier and is no longer to be ridden: done, or dropped.
    let mut stale: Vec<i64> = ours
        .iter()
        .filter(|(ext, r)| !ridden.contains(**ext) && r.date.is_some_and(|d| d >= today))
        .map(|(_, r)| r.id)
        .collect();
    stale.sort_unstable();
    actions.extend(
        stale
            .into_iter()
            .map(|remote_id| Action::Delete { remote_id }),
    );
    actions
}

// ── Network ──────────────────────────────────────────────────────────────────

/// Bring the Intervals.icu calendar in line with `desired`.
///
/// Stops at the first failed request and returns the error; what was done before it
/// stays done, and the next pass compares again, so a half-finished pass heals itself.
pub async fn publish(
    athlete_id: &str,
    api_key: &str,
    today: NaiveDate,
    desired: &[PlannedEvent],
    ridden: &HashSet<String>,
) -> Result<PublishReport> {
    // Back far enough to find an event whose entry has since been moved forward.
    let oldest = today - Duration::days(HISTORY_DAYS);
    let newest = today + Duration::days(PUBLISH_DAYS + 1);
    let remote = super::intervals::fetch_events(athlete_id, api_key, oldest, newest).await?;
    let mut report = PublishReport::default();
    for action in plan_sync(desired, ridden, &remote, today) {
        match action {
            Action::Create(event) => {
                super::intervals::create_event(athlete_id, api_key, &event).await?;
                report.created += 1;
            }
            Action::Update { remote_id, event } => {
                super::intervals::update_event(athlete_id, api_key, remote_id, &event).await?;
                report.updated += 1;
            }
            Action::Delete { remote_id } => {
                super::intervals::delete_event(athlete_id, api_key, remote_id).await?;
                report.deleted += 1;
            }
        }
    }
    Ok(report)
}

// ── Keeping it current ───────────────────────────────────────────────────────

/// What the last pass left behind, so a pass can tell whether it has anything to do.
///
/// The calendar is written from a dozen places (the planner, drag and drop, the
/// coach, program adjustments). Rather than hook each one, the plan is read back every
/// minute and published only when what would be published has changed.
#[derive(Debug, Default)]
pub struct Publisher {
    /// Fingerprint of the last plan sent, and when.
    published: Option<(u64, Instant)>,
    /// Don't try again before this.
    retry_at: Option<Instant>,
}

impl Publisher {
    /// Whether a plan with this fingerprint needs sending at `now`.
    fn due(&self, fp: u64, now: Instant) -> bool {
        if self.retry_at.is_some_and(|t| now < t) {
            return false;
        }
        match self.published {
            Some((last, at)) => last != fp || now.duration_since(at) >= REFRESH_EVERY,
            None => true,
        }
    }

    /// Forget what was sent, so the next pass sends it again.
    fn reset(&mut self) {
        *self = Self::default();
    }

    /// One pass: read the setting, build the plan, publish if it changed.
    pub async fn tick(&mut self, pool: &SqlitePool) {
        let link = match settings::load_intervals(pool).await {
            Ok(l) => l,
            Err(e) => {
                tracing::warn!("Planned-workout publishing could not read its settings: {e}");
                return;
            }
        };
        if !link.publish_plan || link.athlete_id.trim().is_empty() {
            self.reset();
            return;
        }

        let today = chrono::Local::now().date_naive();
        let (desired, ridden) = match desired_events(pool, today).await {
            Ok(d) => d,
            Err(e) => {
                tracing::warn!("Planned-workout publishing could not read the calendar: {e}");
                return;
            }
        };
        let fp = fingerprint(&desired);
        let now = Instant::now();
        if !self.due(fp, now) {
            return;
        }

        // The keyring read is a synchronous D-Bus round trip; keep it off the async
        // workers (see `brief_store::intervals_credentials`).
        let key = tokio::task::spawn_blocking(|| {
            keystore::get_secret(keystore::KEY_INTERVALS_API)
                .unwrap_or(None)
                .unwrap_or_default()
        })
        .await
        .unwrap_or_default();
        if key.trim().is_empty() {
            return;
        }

        match publish(link.athlete_id.trim(), &key, today, &desired, &ridden).await {
            Ok(r) => {
                tracing::info!(
                    "Planned workouts published to Intervals.icu (created {}, updated {}, deleted {})",
                    r.created,
                    r.updated,
                    r.deleted
                );
                self.published = Some((fp, now));
                self.retry_at = None;
            }
            Err(e) => {
                tracing::warn!("Publishing planned workouts to Intervals.icu failed: {e}");
                self.retry_at = Some(now + RETRY_AFTER);
            }
        }
    }
}

/// Run [`Publisher::tick`] once a minute for the life of the app.
pub async fn run(pool: SqlitePool) {
    let mut publisher = Publisher::default();
    // Let the window finish opening before the first network round trip.
    tokio::time::sleep(StdDuration::from_secs(20)).await;
    loop {
        publisher.tick(&pool).await;
        tokio::time::sleep(CHECK_EVERY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::workout::WorkoutCategory;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).expect("hardcoded valid date")
    }

    fn workout(segments: Vec<Segment>) -> Workout {
        Workout {
            id: 7,
            name: "Sweet Spot".into(),
            description: "Two long blocks.".into(),
            duration_secs: segments.iter().map(|s| s.duration_secs).sum(),
            tss: 60.0,
            category: WorkoutCategory::SweetSpot,
            segments,
        }
    }

    fn entry(id: i64, date: &str, item: ScheduledItem, completed: bool) -> CalendarEntry {
        CalendarEntry {
            id,
            item,
            scheduled_date: date.to_string(),
            completed,
            category: WorkoutCategory::SweetSpot,
            tss: 60.0,
            duration_secs: 3600,
            program_id: None,
            adjusted_from: None,
            previous_step_name: None,
        }
    }

    fn planned(id: i64, d: u32, name: &str) -> PlannedEvent {
        PlannedEvent {
            external_id: external_id(id),
            date: day(d),
            name: name.into(),
            description: "- 10m 55%".into(),
            moving_time_secs: None,
        }
    }

    fn remote(id: i64, ext: Option<&str>, d: u32, name: &str) -> RemoteEvent {
        RemoteEvent {
            id,
            external_id: ext.map(String::from),
            date: Some(day(d)),
            name: name.into(),
            description: "- 10m 55%".into(),
        }
    }

    #[test]
    fn should_write_steady_and_ramp_steps_as_percent_of_ftp() {
        let w = workout(vec![
            Segment::ramp(600, 50.0, 75.0, "Warm-up"),
            Segment::steady(480, 90.4, "Interval 1"),
        ]);
        let text = describe_workout(&w);
        assert_eq!(
            text,
            "18 min · TSS 60\nTwo long blocks.\n\n- Warm-up 10m ramp 50-75%\n- Interval 8m 90%"
        );
    }

    #[test]
    fn should_add_cadence_and_odd_durations() {
        let mut seg = Segment::steady(90, 100.0, "");
        seg.cadence_target = Some(95);
        assert_eq!(step_line(&seg), "- 1m30s 100% 95rpm");
        assert_eq!(format_duration(45), "45s");
        assert_eq!(format_duration(3600), "60m");
    }

    #[test]
    fn should_strip_digits_and_percent_from_labels() {
        assert_eq!(clean_label("  4 x 8% Over-Under!  "), "x Over-Under");
        assert_eq!(clean_label("123"), "");
    }

    #[test]
    fn should_skip_zero_length_steps_and_an_empty_note() {
        let mut w = workout(vec![
            Segment::steady(0, 50.0, "x"),
            Segment::steady(60, 50.0, ""),
        ]);
        w.description = String::new();
        assert_eq!(describe_workout(&w), "1 min · TSS 60\n\n- 1m 50%");
    }

    #[test]
    fn should_publish_only_open_entries_from_today_on() {
        let w = workout(vec![Segment::steady(600, 55.0, "")]);
        let workouts = HashMap::from([(7, w)]);
        let item = || ScheduledItem::Workout {
            id: 7,
            name: "Sweet Spot".into(),
        };
        let entries = vec![
            entry(1, "2026-12-18", item(), false), // yesterday
            entry(2, "2026-12-19", item(), true),  // done
            entry(3, "2026-12-20", item(), false),
            entry(4, "not a date", item(), false),
            entry(
                5,
                "2026-12-19",
                ScheduledItem::Workout {
                    id: 99, // deleted from the library
                    name: "Gone".into(),
                },
                false,
            ),
        ];
        let events = events_for(&entries, &workouts, day(19));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].external_id, "cycle-3");
        assert_eq!(events[0].date, day(20));
        assert_eq!(events[0].moving_time_secs, None);
    }

    #[test]
    fn should_send_a_routes_duration_and_a_plain_note() {
        let entries = vec![entry(
            9,
            "2026-12-21",
            ScheduledItem::Route {
                id: 2,
                name: "Hoge Veluwe".into(),
            },
            false,
        )];
        let events = events_for(&entries, &HashMap::new(), day(19));
        assert_eq!(events[0].moving_time_secs, Some(3600));
        assert!(events[0].description.starts_with("GPX route: Hoge Veluwe."));
        assert!(events[0].description.contains("1h00"));
    }

    #[test]
    fn should_order_events_by_day_then_id() {
        let w = workout(vec![Segment::steady(600, 55.0, "")]);
        let workouts = HashMap::from([(7, w)]);
        let item = ScheduledItem::Workout {
            id: 7,
            name: "A".into(),
        };
        let entries = vec![
            entry(2, "2026-12-22", item.clone(), false),
            entry(1, "2026-12-22", item.clone(), false),
            entry(3, "2026-12-20", item, false),
        ];
        let ids: Vec<_> = events_for(&entries, &workouts, day(19))
            .into_iter()
            .map(|e| e.external_id)
            .collect();
        assert_eq!(ids, ["cycle-3", "cycle-1", "cycle-2"]);
    }

    #[test]
    fn should_create_what_is_missing_remotely() {
        let actions = plan_sync(&[planned(1, 20, "A")], &HashSet::new(), &[], day(19));
        assert_eq!(actions, vec![Action::Create(planned(1, 20, "A"))]);
    }

    #[test]
    fn should_do_nothing_when_remote_already_matches() {
        let actions = plan_sync(
            &[planned(1, 20, "A")],
            &HashSet::new(),
            &[remote(50, Some("cycle-1"), 20, "A")],
            day(19),
        );
        assert!(actions.is_empty());
    }

    #[test]
    fn should_update_when_the_day_or_name_changed() {
        let moved = plan_sync(
            &[planned(1, 21, "A")],
            &HashSet::new(),
            &[remote(50, Some("cycle-1"), 20, "A")],
            day(19),
        );
        assert_eq!(
            moved,
            vec![Action::Update {
                remote_id: 50,
                event: planned(1, 21, "A")
            }]
        );
        let renamed = plan_sync(
            &[planned(1, 20, "B")],
            &HashSet::new(),
            &[remote(50, Some("cycle-1"), 20, "A")],
            day(19),
        );
        assert_eq!(renamed.len(), 1);
    }

    #[test]
    fn should_delete_published_events_no_longer_planned() {
        let actions = plan_sync(
            &[],
            &HashSet::new(),
            &[remote(50, Some("cycle-1"), 20, "A")],
            day(19),
        );
        assert_eq!(actions, vec![Action::Delete { remote_id: 50 }]);
    }

    #[test]
    fn should_keep_a_ridden_workout_on_the_calendar() {
        // Finishing a workout takes it out of what is still to publish. That must not
        // read as "no longer planned", or the done disappear while the missed stay.
        let ridden = HashSet::from([external_id(1)]);
        for d in [19, 20] {
            // today, and one ridden ahead of its day
            let on_calendar = [remote(50, Some("cycle-1"), d, "A")];
            assert_eq!(plan_sync(&[], &ridden, &on_calendar, day(19)), vec![]);
        }
    }

    #[tokio::test]
    async fn should_leave_the_event_alone_from_planned_to_ridden_and_drop_it_when_unplanned() {
        let pool = db::testing::test_pool().await;
        let workout = db::save_workout(&pool, &db::testing::sample_workout())
            .await
            .unwrap();
        let entry = db::schedule_workout(&pool, workout, "2026-12-19", None)
            .await
            .unwrap();
        let (planned, ridden) = desired_events(&pool, day(19)).await.unwrap();
        assert!(ridden.is_empty());
        let Some(Action::Create(event)) = plan_sync(&planned, &ridden, &[], day(19)).pop() else {
            panic!("a planned workout is published");
        };
        let on_calendar = [RemoteEvent {
            id: 50,
            external_id: Some(event.external_id),
            date: Some(event.date),
            name: event.name,
            description: event.description,
        }];

        // The ride finishes.
        db::complete_today_calendar_entry(&pool, workout, "2026-12-19")
            .await
            .unwrap();
        let (planned, ridden) = desired_events(&pool, day(19)).await.unwrap();
        assert!(planned.is_empty());
        assert_eq!(ridden, HashSet::from([external_id(entry)]));
        assert_eq!(plan_sync(&planned, &ridden, &on_calendar, day(19)), vec![]);

        // Un-ticked, it is planned again and already there.
        db::set_entry_completed(&pool, entry, false).await.unwrap();
        let (planned, ridden) = desired_events(&pool, day(19)).await.unwrap();
        assert_eq!(plan_sync(&planned, &ridden, &on_calendar, day(19)), vec![]);

        // Taken off the calendar here, it goes there too.
        db::delete_calendar_entry_by_id(&pool, entry).await.unwrap();
        let (planned, ridden) = desired_events(&pool, day(19)).await.unwrap();
        assert_eq!(
            plan_sync(&planned, &ridden, &on_calendar, day(19)),
            vec![Action::Delete { remote_id: 50 }]
        );
    }

    #[test]
    fn should_still_delete_what_was_unplanned_beside_a_ridden_workout() {
        let ridden = HashSet::from([external_id(1)]);
        let actions = plan_sync(
            &[],
            &ridden,
            &[
                remote(50, Some("cycle-1"), 19, "A"),
                remote(51, Some("cycle-11"), 19, "B"),
                remote(52, Some("cycle-1"), 19, "A"), // a duplicate of the ridden one
            ],
            day(19),
        );
        assert_eq!(
            actions,
            vec![
                Action::Delete { remote_id: 52 },
                Action::Delete { remote_id: 51 }
            ]
        );
    }

    #[test]
    fn should_never_touch_events_it_does_not_own() {
        let actions = plan_sync(
            &[],
            &HashSet::new(),
            &[
                remote(1, None, 20, "Hand-made"),
                remote(2, Some("strava-9"), 20, "Other app"),
            ],
            day(19),
        );
        assert!(actions.is_empty());
    }

    #[test]
    fn should_delete_duplicates_of_one_external_id() {
        let actions = plan_sync(
            &[planned(1, 20, "A")],
            &HashSet::new(),
            &[
                remote(50, Some("cycle-1"), 20, "A"),
                remote(51, Some("cycle-1"), 20, "A"),
            ],
            day(19),
        );
        assert_eq!(actions, vec![Action::Delete { remote_id: 51 }]);
    }

    #[test]
    fn should_ignore_trailing_whitespace_in_remote_description() {
        let mut r = remote(50, Some("cycle-1"), 20, "A");
        r.description = "- 10m 55%\n".into();
        assert!(plan_sync(&[planned(1, 20, "A")], &HashSet::new(), &[r], day(19)).is_empty());
    }

    #[test]
    fn should_change_the_fingerprint_only_when_the_plan_changes() {
        let a = vec![planned(1, 20, "A")];
        assert_eq!(fingerprint(&a), fingerprint(&a.clone()));
        assert_ne!(fingerprint(&a), fingerprint(&[planned(1, 21, "A")]));
        assert_ne!(fingerprint(&a), fingerprint(&[]));
    }

    #[test]
    fn should_leave_past_events_alone_but_still_move_them_forward() {
        // Yesterday's published event is history once its entry is gone...
        let gone = plan_sync(
            &[],
            &HashSet::new(),
            &[remote(50, Some("cycle-1"), 18, "A")],
            day(19),
        );
        assert!(gone.is_empty());
        // ...but is updated if its entry has been moved to a later day.
        let moved = plan_sync(
            &[planned(1, 21, "A")],
            &HashSet::new(),
            &[remote(50, Some("cycle-1"), 18, "A")],
            day(19),
        );
        assert_eq!(moved.len(), 1);
        assert!(matches!(moved[0], Action::Update { remote_id: 50, .. }));
    }

    #[test]
    fn should_publish_first_then_only_on_change_or_after_the_refresh() {
        let t0 = Instant::now();
        let mut p = Publisher::default();
        assert!(p.due(1, t0));
        p.published = Some((1, t0));
        assert!(!p.due(1, t0 + StdDuration::from_secs(60)));
        assert!(p.due(2, t0 + StdDuration::from_secs(60)));
        assert!(p.due(1, t0 + REFRESH_EVERY));
    }

    #[test]
    fn should_wait_out_the_retry_delay_after_a_failure() {
        let t0 = Instant::now();
        let p = Publisher {
            retry_at: Some(t0 + RETRY_AFTER),
            ..Publisher::default()
        };
        assert!(!p.due(1, t0 + StdDuration::from_secs(60)));
        assert!(p.due(1, t0 + RETRY_AFTER));
    }

    #[test]
    fn should_forget_what_was_sent_when_publishing_is_turned_off() {
        let t0 = Instant::now();
        let mut p = Publisher {
            published: Some((1, t0)),
            ..Publisher::default()
        };
        p.reset();
        assert!(p.due(1, t0));
    }

    #[test]
    fn should_leave_tss_off_the_summary_when_the_library_has_none() {
        let mut w = workout(vec![Segment::steady(3600, 60.0, "")]);
        w.tss = 0.0;
        assert_eq!(summary_line(&w).as_deref(), Some("1h00"));
        w.duration_secs = 0;
        assert_eq!(summary_line(&w), None);
    }
}
