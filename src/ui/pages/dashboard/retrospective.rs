//! The retrospective: the coach's look back over the last week or month.

use adw::prelude::*;
use chrono::{Duration, Local, NaiveDate};
use gtk::glib;
use sqlx::SqlitePool;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::ai_output::AiOutput;
use crate::ai::coach::{get_suggestion, WellnessSnapshot};
use crate::ai::retrospective::{
    build_retrospective_prompt, RetroPeriod, RetroSession, RetrospectiveContext,
};
use crate::data::db::{self, WellnessEntry};
use crate::data::{ai_cache, athlete::AthleteProfile, keystore, settings};
use crate::training::fitness::compute_load_metrics;
use crate::ui::AiFailure;

/// How many days each retrospective looks back over.
fn period_days(period: RetroPeriod) -> i64 {
    match period {
        RetroPeriod::Weekly => 7,
        RetroPeriod::Monthly => 30,
    }
}

/// Turn database wellness rows into the shape the prompts take.
fn wellness_snapshots(entries: &[WellnessEntry]) -> Vec<WellnessSnapshot> {
    entries
        .iter()
        .map(|w| WellnessSnapshot {
            date: w.date.format("%Y-%m-%d").to_string(),
            hrv: w.hrv,
            resting_hr: w.resting_hr,
            sleep_hours: w.sleep_secs.map(|s| s as f32 / 3600.0),
            sleep_score: w.sleep_score,
            steps: w.steps,
            calories: w.calories,
        })
        .collect()
}

/// The two texts, the week's first.
const PERIODS: [RetroPeriod; 2] = [RetroPeriod::Weekly, RetroPeriod::Monthly];

/// What the open dialog is updated through.
struct View {
    outputs: [AiOutput; 2],
    generate_btn: gtk::Button,
    spinner: gtk::Spinner,
}

impl View {
    fn output(&self, period: RetroPeriod) -> &AiOutput {
        match period {
            RetroPeriod::Weekly => &self.outputs[0],
            RetroPeriod::Monthly => &self.outputs[1],
        }
    }

    /// Show whether a retrospective is being written, and for which period.
    fn set_writing(&self, period: Option<RetroPeriod>) {
        self.generate_btn.set_sensitive(period.is_none());
        self.spinner.set_visible(period.is_some());
        self.spinner.set_spinning(period.is_some());
        if let Some(period) = period {
            self.output(period).set_status(&format!(
                "Your coach is looking back over the {}…",
                period.label()
            ));
        }
    }
}

/// Asks for retrospectives and shows them. Lives as long as the page; the dialog does not.
///
/// A request belongs to this and not to the dialog that started it. The rider pays for the
/// answer, so closing the dialog neither loses it nor allows a second one to be sent.
pub struct Retrospective {
    pool: SqlitePool,
    rt: tokio::runtime::Handle,
    athlete: Rc<RefCell<AthleteProfile>>,
    /// The period being written about, from the press until the answer.
    writing: Cell<Option<RetroPeriod>>,
    /// The dialog on screen, if there is one.
    view: RefCell<Option<View>>,
}

impl Retrospective {
    pub fn new(
        pool: SqlitePool,
        rt: tokio::runtime::Handle,
        athlete: Rc<RefCell<AthleteProfile>>,
    ) -> Rc<Self> {
        Rc::new(Self {
            pool,
            rt,
            athlete,
            writing: Cell::new(None),
            view: RefCell::new(None),
        })
    }

    /// Open the dialog over `parent`, with the last retrospective of each period.
    pub fn open(self: &Rc<Self>, parent: &impl IsA<gtk::Widget>) {
        let week = gtk::ToggleButton::builder()
            .label("Week")
            .active(true)
            .tooltip_text("Look back over the last 7 days")
            .build();
        let month = gtk::ToggleButton::builder()
            .label("Month")
            .group(&week)
            .tooltip_text("Look back over the last 30 days")
            .build();
        let periods = gtk::Box::builder()
            .css_classes(["linked"])
            .hexpand(true)
            .build();
        periods.append(&week);
        periods.append(&month);
        let spinner = gtk::Spinner::new();
        let generate_btn = gtk::Button::builder()
            .label("Generate")
            .tooltip_text("Ask your coach to write this retrospective")
            .build();
        let controls = gtk::Box::builder().spacing(12).build();
        controls.append(&periods);
        controls.append(&spinner);
        controls.append(&generate_btn);

        let outputs = PERIODS.map(|period| {
            AiOutput::new(
                &format!(
                    "Select Generate and your coach looks back over the last {} days.",
                    period_days(period)
                ),
                12,
            )
        });
        let texts = gtk::Stack::builder().vhomogeneous(false).build();
        for (output, period) in outputs.iter().zip(PERIODS) {
            texts.add_named(&output.container, Some(period.label()));
        }
        month.connect_toggled(glib::clone!(
            #[weak]
            texts,
            move |month| texts.set_visible_child_name(shown(month).label())
        ));
        generate_btn.connect_clicked(glib::clone!(
            #[strong(rename_to = this)]
            self,
            #[weak]
            month,
            move |_| this.generate(shown(&month))
        ));

        let card = gtk::Box::builder().css_classes(["card"]).build();
        texts.set_hexpand(true);
        card.append(&texts);
        let content = super::dialog_content();
        content.append(&controls);
        content.append(&card);
        let dialog = super::dialog("Retrospective", &content, Some(super::READING_HEIGHT));

        let view = View {
            outputs,
            generate_btn,
            spinner,
        };
        view.set_writing(self.writing.get());
        *self.view.borrow_mut() = Some(view);
        dialog.connect_closed(glib::clone!(
            #[strong(rename_to = this)]
            self,
            move |_| {
                this.view.replace(None);
            }
        ));
        for period in PERIODS {
            self.restore(period);
        }
        dialog.present(Some(parent));
    }

    /// Fill in the last retrospective of `period`, unless a new one is on its way.
    fn restore(self: &Rc<Self>, period: RetroPeriod) {
        let pool = self.pool.clone();
        let this = Rc::clone(self);
        crate::ui::spawn_to_main(
            &self.rt,
            async move {
                // Without it the dialog offers to write one, which is no loss.
                ai_cache::retrospective(&pool, period)
                    .await
                    .unwrap_or_else(|e| {
                        tracing::warn!("Could not read cached retrospective: {e}");
                        None
                    })
            },
            move |cached| {
                let view = this.view.borrow();
                if let (Some(view), Some(text)) = (view.as_ref(), cached) {
                    if this.writing.get() != Some(period) {
                        view.output(period).set_text(&text);
                    }
                }
            },
        );
    }

    /// Ask the coach. Bills the rider's key, so only ever from a press, and one at a time.
    fn generate(self: &Rc<Self>, period: RetroPeriod) {
        if self.writing.get().is_some() {
            return;
        }
        let api_key = match keystore::get_secret(keystore::KEY_ANTHROPIC) {
            Ok(Some(key)) if !key.trim().is_empty() => key,
            _ => {
                self.finish(period, Err(AiFailure::NoApiKey));
                return;
            }
        };
        self.writing.set(Some(period));
        if let Some(view) = self.view.borrow().as_ref() {
            view.set_writing(Some(period));
        }
        let pool = self.pool.clone();
        let athlete = self.athlete.borrow().clone();
        let today = Local::now().date_naive();
        let this = Rc::clone(self);
        crate::ui::spawn_to_main(
            &self.rt,
            async move {
                let text = write(&pool, &api_key, athlete, period, today).await?;
                // Kept here rather than by whoever asked, who may have closed the dialog.
                if let Err(e) = ai_cache::set_retrospective(&pool, period, &text).await {
                    tracing::error!("Could not save the retrospective: {e}");
                }
                Ok(text)
            },
            move |result| this.finish(period, result),
        );
    }

    fn finish(&self, period: RetroPeriod, result: Result<String, AiFailure>) {
        self.writing.set(None);
        let view = self.view.borrow();
        let Some(view) = view.as_ref() else { return };
        view.set_writing(None);
        match result {
            Ok(text) => view.output(period).set_text(&text),
            Err(failure) => view.output(period).set_status(failure.message()),
        }
    }
}

/// The period the two toggles are on.
fn shown(month: &gtk::ToggleButton) -> RetroPeriod {
    if month.is_active() {
        RetroPeriod::Monthly
    } else {
        RetroPeriod::Weekly
    }
}

/// Read the period's training and have the coach write about it.
async fn write(
    pool: &SqlitePool,
    api_key: &str,
    athlete: AthleteProfile,
    period: RetroPeriod,
    today: NaiveDate,
) -> Result<String, AiFailure> {
    let days = period_days(period);
    let start_date = today - Duration::days(days - 1);
    let start_utc = start_date
        .and_hms_opt(0, 0, 0)
        .expect("midnight is always valid")
        .and_utc()
        .to_rfc3339();
    let end_utc = today
        .and_hms_opt(23, 59, 59)
        .expect("end of day is always valid")
        .and_utc()
        .to_rfc3339();
    let data = load_retro_prompt_data(pool, &start_utc, &end_utc, start_date, today)
        .await
        .map_err(|e| {
            tracing::error!("Could not read training history for retrospective: {e}");
            AiFailure::DataUnavailable
        })?;

    let ftp_watts = athlete.ftp_watts;
    let load_on = |day| compute_load_metrics(&data.all_rides, &data.intervals_all, ftp_watts, day);
    let end = load_on(today);
    let ctx = RetrospectiveContext {
        athlete,
        period,
        sessions: retro_sessions(&data.records, &data.icu_acts, ftp_watts, start_date, today),
        wellness: wellness_snapshots(&data.wellness),
        // Fitness at the start as well, so the prompt can say which way it went.
        ctl_start: load_on(today - Duration::days(days)).ctl,
        ctl_end: end.ctl,
        atl_end: end.atl,
        tsb_end: end.tsb(),
        athlete_context: data.athlete_context,
    };
    get_suggestion(api_key, &build_retrospective_prompt(&ctx), 2048)
        .await
        .map_err(|e| {
            tracing::error!("AI retrospective failed: {e}");
            AiFailure::from(&e)
        })
}

/// The training history behind a retrospective prompt.
struct RetroPromptData {
    /// Sessions inside the retrospective period.
    records: Vec<db::SessionRecord>,
    icu_acts: Vec<db::IntervalsActivity>,
    intervals_all: Vec<(NaiveDate, f32)>,
    wellness: Vec<db::WellnessEntry>,
    /// Every ride ever, as summaries — the fitness trend needs history from
    /// before the period. Summaries, not records: the trend only reads stored
    /// metrics, and loading each ride's samples to compute figures the columns
    /// already hold costs half a megabyte of JSON per riding hour.
    all_rides: Vec<db::SessionSummary>,
    athlete_context: String,
}

/// Load the history a retrospective is based on. The first failure ends it: half a history
/// would be written about as if it were all of it.
async fn load_retro_prompt_data(
    pool: &SqlitePool,
    start_utc: &str,
    end_utc: &str,
    start_date: NaiveDate,
    today: NaiveDate,
) -> anyhow::Result<RetroPromptData> {
    Ok(RetroPromptData {
        records: db::load_sessions_between(pool, start_utc, end_utc).await?,
        icu_acts: db::load_unlinked_intervals_activities(pool).await?,
        intervals_all: db::load_intervals_tss_pairs(pool).await?,
        wellness: db::load_wellness_between(
            pool,
            &start_date.format("%Y-%m-%d").to_string(),
            &today.format("%Y-%m-%d").to_string(),
        )
        .await?,
        all_rides: db::load_session_summaries(pool).await?,
        athlete_context: settings::coaching_context(pool).await?,
    })
}

/// Every activity inside the retrospective period, in date order.
///
/// In-app sessions and unlinked Intervals.icu activities are merged; power and
/// work only carry meaning for cycling, so other sports leave them empty rather
/// than reporting zeros the AI would read as a very easy ride.
fn retro_sessions(
    records: &[db::SessionRecord],
    icu_acts: &[db::IntervalsActivity],
    ftp_watts: u32,
    start_date: NaiveDate,
    today: NaiveDate,
) -> Vec<RetroSession> {
    let mut sessions: Vec<RetroSession> = records
        .iter()
        .map(|r| RetroSession {
            date: r
                .session
                .started_at
                .with_timezone(&Local)
                .date_naive()
                .format("%Y-%m-%d")
                .to_string(),
            name: r.workout_name.clone(),
            sport_type: "Cycling".to_string(),
            duration_mins: r.session.duration_secs() as u32 / 60,
            avg_power: r.session.average_power().map(|p| p as u32),
            tss: r.session.tss(ftp_watts),
            kj: r.session.kilojoules(),
        })
        .collect();

    for act in icu_acts {
        if act.date < start_date || act.date > today {
            continue;
        }
        let sport = crate::data::sport::normalize_sport_type(&act.sport_type);
        let is_cycling = sport == "Cycling";
        sessions.push(RetroSession {
            date: act.date.format("%Y-%m-%d").to_string(),
            name: if act.name.is_empty() {
                None
            } else {
                Some(act.name.clone())
            },
            sport_type: sport,
            duration_mins: act.duration_secs.unwrap_or(0) / 60,
            avg_power: if is_cycling { act.average_watts } else { None },
            tss: act.tss,
            kj: if is_cycling {
                act.average_watts
                    .and_then(|w| act.duration_secs.map(|d| w as f32 * d as f32 / 1000.0))
                    .unwrap_or(0.0)
            } else {
                0.0
            },
        });
    }

    sessions.sort_by(|a, b| a.date.cmp(&b.date));
    sessions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_look_back_a_week_and_a_month() {
        assert_eq!(period_days(RetroPeriod::Weekly), 7);
        assert_eq!(period_days(RetroPeriod::Monthly), 30);
    }

    #[test]
    fn should_carry_every_wellness_field_into_the_prompt() {
        let entry = WellnessEntry {
            date: NaiveDate::from_ymd_opt(2026, 8, 7).expect("hardcoded valid date"),
            hrv: Some(58.0),
            resting_hr: Some(46),
            sleep_secs: Some(27_000),
            sleep_score: Some(84),
            steps: Some(9_400),
            calories: Some(2_650),
        };
        let snapshots = wellness_snapshots(&[entry]);
        let snapshot = snapshots.first().expect("one entry in, one out");
        assert_eq!(snapshot.date, "2026-08-07");
        assert_eq!(snapshot.hrv, Some(58.0));
        assert_eq!(snapshot.resting_hr, Some(46));
        assert_eq!(snapshot.sleep_hours, Some(7.5));
        assert_eq!(snapshot.sleep_score, Some(84));
        assert_eq!(snapshot.steps, Some(9_400));
        assert_eq!(snapshot.calories, Some(2_650));
    }

    #[test]
    fn should_send_no_wellness_when_nothing_is_synced() {
        assert!(wellness_snapshots(&[]).is_empty());
    }
}
