//! The Dashboard: whether to train today, what to ride, and how the training is going.
//!
//! Every section is built once and filled through setters, so a reload makes no widgets. A
//! reload comes in two parts. The day itself ([`day`]) is cheap and draws all but two
//! sections. Zones and best power come from every ride's samples ([`RideTotalsStore`]) and
//! follow when they are ready. See docs/DASHBOARD_PLAN.md.

pub(crate) mod ai_output;
mod best_power;
pub(crate) mod coach;
mod day;
mod form;
pub(crate) mod ftp_check_in;
mod history;
pub(crate) mod retrospective;
#[cfg(test)]
mod screenshots;
mod today_card;
mod weekly;
mod words;
mod zones;

use adw::prelude::*;
use chrono::{Duration, Local, NaiveDate};
use gtk::glib;
use sqlx::SqlitePool;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use crate::data::athlete::AthleteProfile;
use crate::data::db;
use crate::data::ride_totals::{RideTotals, RideTotalsStore};
use crate::data::settings;
use crate::data::workout::Workout;
use crate::training::analytics::{
    compute_hr_zones, compute_power_curve, compute_volume_totals, compute_weekly_tss,
    compute_zone_seconds, recovery_signals, MIN_WELLNESS_READINGS, RECENT_WINDOW_DAYS,
};
use crate::training::fitness::compute_pmc_series;
use crate::training::ftp_detect::{self, Snooze};
use crate::ui::brief_store::BriefStore;
use crate::ui::widgets::api_key_banner::ApiKeyBanner;
use crate::ui::widgets::recovery_check::RecoveryCheck;

use best_power::BestPower;
use coach::CoachSection;
use day::{load_day, DayData};
use form::FormSection;
use ftp_check_in::Answers;
use history::History;
use retrospective::Retrospective;
use today_card::{Action, TodayCard};
use weekly::Weekly;
use words::Word;
use zones::ZonesSection;

/// A section's heading and a quiet caption at the other end of the same line.
fn section(title: &str) -> (gtk::Box, gtk::Label) {
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .build();
    let head = gtk::Box::builder().spacing(18).build();
    head.append(
        &gtk::Label::builder()
            .label(title)
            .xalign(0.0)
            .css_classes(["heading"])
            .build(),
    );
    let caption = gtk::Label::builder()
        .xalign(1.0)
        .hexpand(true)
        .wrap(true)
        .css_classes(["caption", "dim-label"])
        .build();
    head.append(&caption);
    root.append(&head);
    (root, caption)
}

/// The box inside a card, with a card's margins.
fn card_content(spacing: i32) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(spacing)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build()
}

fn card(content: &gtk::Box) -> gtk::Box {
    let card = gtk::Box::builder()
        .css_classes(["card"])
        .vexpand(true)
        .build();
    content.set_hexpand(true);
    card.append(content);
    card
}

/// How tall a dialog that is all text opens.
const READING_HEIGHT: i32 = 600;

/// The box inside a dialog.
fn dialog_content() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(12)
        .margin_bottom(24)
        .margin_start(24)
        .margin_end(24)
        .build()
}

/// A dialog with a header bar and scrolling content, `height` tall or as tall as the content
/// when that is `None`.
fn dialog(title: &str, content: &gtk::Box, height: Option<i32>) -> adw::Dialog {
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(content)
            .build(),
    ));
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(600)
        .child(&view)
        .build();
    // Never set to -1: only a height that was not set at all follows the content.
    if let Some(height) = height {
        dialog.set_content_height(height);
    }
    dialog
}

/// What comes from the rides' samples, and what the check-in needs beside it.
struct Figures {
    totals: Arc<RideTotals>,
    /// The day of the most recent FTP change, whatever made it.
    last_ftp_change: Option<NaiveDate>,
    snooze: Option<Snooze>,
}

async fn load_figures(pool: &SqlitePool, store: &RideTotalsStore) -> anyhow::Result<Figures> {
    Ok(Figures {
        totals: store.get(pool).await?,
        // Oldest first, so the last entry is the latest change.
        last_ftp_change: db::load_ftp_history(pool)
            .await?
            .last()
            .map(|(day, _)| *day),
        snooze: settings::ftp_check_in_snooze(pool).await?,
    })
}

/// Everything the page needs from the rest of the app.
pub struct Links {
    pub on_start: Rc<dyn Fn(Workout)>,
    pub on_open_calendar: Rc<dyn Fn()>,
    pub on_go_to_coaching: Rc<dyn Fn()>,
    pub on_toast: Rc<dyn Fn(adw::Toast)>,
    /// Whether a ride is under way. The rides' samples are not read during one.
    pub riding: Rc<dyn Fn() -> bool>,
}

pub struct DashboardPage {
    root: gtk::Box,
    api_banner: ApiKeyBanner,
    /// "welcome" before the first use, "day" after.
    views: gtk::Stack,
    form: Rc<FormSection>,
    recovery_section: gtk::Box,
    recovery: RecoveryCheck,
    recovery_caption: gtk::Label,
    today: Rc<TodayCard>,
    history: History,
    weekly: Weekly,
    zones: ZonesSection,
    best_power: BestPower,
    coach: Rc<CoachSection>,

    pool: SqlitePool,
    rt: tokio::runtime::Handle,
    athlete: Rc<RefCell<AthleteProfile>>,
    links: Links,
    totals: Arc<RideTotalsStore>,
    /// Counts the reloads. What an overtaken one brings back is dropped.
    reloads: Cell<u64>,
    /// Asked to reload while out of sight, and still to do so.
    stale: Cell<bool>,
    /// The day on screen.
    date: Cell<NaiveDate>,
}

impl DashboardPage {
    /// The page fills itself when it is first shown. Call [`Self::reload`] whenever data may
    /// have changed.
    pub fn new(
        pool: SqlitePool,
        rt: tokio::runtime::Handle,
        athlete: Rc<RefCell<AthleteProfile>>,
        links: Links,
        brief_store: &Rc<BriefStore>,
    ) -> Rc<Self> {
        let page = Rc::new_cyclic(|page: &std::rc::Weak<Self>| {
            let today = TodayCard::new(Rc::clone(&links.on_start), {
                let page = page.clone();
                move |action, button| {
                    if let Some(page) = page.upgrade() {
                        page.act(action, button);
                    }
                }
            });
            let coach = CoachSection::new(
                Rc::clone(brief_store),
                Retrospective::new(pool.clone(), rt.clone(), Rc::clone(&athlete)),
                Self::ftp_answers(page),
            );
            let (recovery_section, recovery_caption) = section("Recovery Check");
            Self {
                root: gtk::Box::new(gtk::Orientation::Vertical, 0),
                api_banner: ApiKeyBanner::new("Add an API key to get your morning brief"),
                views: gtk::Stack::builder().vhomogeneous(false).build(),
                form: FormSection::new({
                    let page = page.clone();
                    move |picked| {
                        if let Some(page) = page.upgrade() {
                            page.today.look_at(picked);
                        }
                    }
                }),
                recovery_section,
                recovery: RecoveryCheck::new(),
                recovery_caption,
                today,
                history: History::new(),
                weekly: Weekly::new(),
                zones: ZonesSection::new(),
                best_power: BestPower::new(),
                coach,
                pool,
                rt,
                athlete,
                links,
                totals: Arc::default(),
                reloads: Cell::new(0),
                stale: Cell::new(true),
                date: Cell::new(Local::now().date_naive()),
            }
        });
        page.lay_out();

        // Weak: the root is the page's own.
        page.root.connect_map(glib::clone!(
            #[weak]
            page,
            move |_| {
                if page.stale.get() {
                    page.reload();
                }
            }
        ));
        // The store keeps this for as long as the app runs, and so does the window this page.
        brief_store.observe({
            let page = Rc::downgrade(&page);
            let last = RefCell::new(None);
            move |state| {
                let Some(page) = page.upgrade() else { return };
                page.coach.set_brief(state);
                // The store also tells of loading and failing, which changes nothing above.
                if *last.borrow() != state.brief {
                    last.replace(state.brief.clone());
                    page.reload();
                }
            }
        });
        page
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    fn lay_out(self: &Rc<Self>) {
        self.recovery_section.append(self.recovery.widget());
        let pair = gtk::Box::builder().spacing(18).homogeneous(true).build();
        pair.append(self.weekly.widget());
        pair.append(self.zones.widget());

        let sections = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(24)
            // In a window taller than the page the cards keep their own height.
            .valign(gtk::Align::Start)
            .build();
        sections.append(self.form.widget());
        sections.append(&self.recovery_section);
        sections.append(self.today.widget());
        sections.append(self.history.widget());
        sections.append(&pair);
        sections.append(self.best_power.widget());
        sections.append(self.coach.widget());

        // Nothing until the first load says which of the two it is.
        self.views.add_child(&gtk::Box::default());
        self.views.add_named(&sections, Some("day"));
        self.views.add_named(&self.welcome(), Some("welcome"));

        let clamp = adw::Clamp::builder()
            .maximum_size(900)
            .margin_top(24)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .child(&self.views)
            .build();
        self.root.append(self.api_banner.widget());
        self.root.append(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .vexpand(true)
                .child(&clamp)
                .build(),
        );
    }

    /// Read the day and show it. Out of sight this only notes that it is due.
    pub fn reload(self: &Rc<Self>) {
        if !self.root.is_mapped() {
            self.stale.set(true);
            return;
        }
        self.stale.set(false);
        let reload = self.reloads.get() + 1;
        self.reloads.set(reload);

        let pool = self.pool.clone();
        let date = Local::now().date_naive();
        let page = Rc::downgrade(self);
        crate::ui::spawn_to_main(
            &self.rt,
            async move { load_day(&pool, date).await },
            move |loaded| {
                let Some(page) = page.upgrade().filter(|p| p.reloads.get() == reload) else {
                    return;
                };
                match loaded {
                    Ok(day) => {
                        page.show_day(&day);
                        page.load_figures(reload);
                    }
                    // The last good view stays up: an empty page would tell a rider with
                    // years of history that they are new here.
                    Err(e) => {
                        tracing::error!("Could not load the dashboard: {e}");
                        page.toast("Could not load your dashboard");
                    }
                }
            },
        );
    }

    /// Fill zones, best power and the FTP check-in, which need every ride's samples. During a ride they stay as
    /// they are: the reload that follows it brings them up to date.
    fn load_figures(self: &Rc<Self>, reload: u64) {
        if (self.links.riding)() {
            return;
        }
        let pool = self.pool.clone();
        let store = Arc::clone(&self.totals);
        let page = Rc::downgrade(self);
        crate::ui::spawn_to_main(
            &self.rt,
            async move { load_figures(&pool, &store).await },
            move |figures| {
                let Some(page) = page.upgrade().filter(|p| p.reloads.get() == reload) else {
                    return;
                };
                match figures {
                    Ok(figures) => page.show_figures(&figures),
                    Err(e) => {
                        tracing::error!("Could not add up the rides: {e}");
                        page.toast("Could not load your zones and best power");
                    }
                }
            },
        );
    }

    fn show_day(&self, day: &DayData) {
        self.date.set(day.date);
        let ftp = self.athlete.borrow().ftp_watts;
        let metrics = day.metrics(ftp);
        let new_here = !day.first_use_done
            && day.rides.is_empty()
            && day.entry.is_none()
            && metrics.ctl == 0.0;
        self.views
            .set_visible_child_name(if new_here { "welcome" } else { "day" });
        if new_here {
            return;
        }
        self.api_banner.refresh();

        let form = (metrics.ctl > 0.0 || metrics.atl > 0.0).then_some(metrics);
        let signals = recovery_signals(&day.wellness, day.date, MIN_WELLNESS_READINGS);
        let choice = day.choice(ftp);
        let word = day.brief.as_ref().map(|brief| Word {
            verdict: brief.verdict,
            why: brief.session_slice(),
        });
        self.form.set(
            words::verdict(choice.as_ref(), word, form.map(|m| m.tsb()), &signals),
            form,
            choice.as_ref(),
        );
        self.recovery.set(&signals);
        self.recovery_caption.set_label(if day.brief.is_some() {
            "What the coach weighed alongside your form. Grey band: within 5% of your average."
        } else {
            "Grey band: within 5% of your average."
        });
        self.today.set(day, choice.as_ref(), ftp);
        // A reload can leave the rider's pick where it was.
        self.today.look_at(self.form.picked());

        self.history.set(
            compute_pmc_series(
                &day.rides,
                &day.intervals_pairs,
                ftp,
                day.date,
                history::DAYS,
            ),
            day.activities.len(),
        );
        self.weekly.set(
            compute_weekly_tss(
                &day.rides,
                &day.intervals_pairs,
                ftp,
                day.date,
                weekly::WEEKS,
            )
            .into_iter()
            .map(|(_, tss)| tss),
            &compute_volume_totals(&day.rides, &day.activities, day.date),
            day.date,
        );
    }

    fn show_figures(&self, figures: &Figures) {
        let totals = &figures.totals;
        let athlete = self.athlete.borrow();
        self.zones.set(
            &compute_zone_seconds(&totals.figures, athlete.ftp_watts),
            &compute_hr_zones(&totals.figures, athlete.max_hr),
        );
        self.best_power.set(compute_power_curve(
            &totals.figures,
            self.date.get() - Duration::days(RECENT_WINDOW_DAYS),
        ));
        self.coach.set_check_in(
            ftp_detect::card(
                &totals.evidence,
                athlete.ftp_watts,
                figures.last_ftp_change,
                self.date.get(),
                figures.snooze.as_ref(),
            ),
            athlete.ftp_watts,
            self.date.get(),
        );
    }

    /// What the check-in's buttons do. Accepting also stores a snooze, last of all, so the
    /// reload after that sees both.
    fn ftp_answers(page: &std::rc::Weak<Self>) -> Answers {
        let (accept, snooze) = (page.clone(), page.clone());
        Answers {
            on_accept: Rc::new(move |new_ftp| {
                if let Some(page) = accept.upgrade() {
                    crate::ui::ftp_change::accept(
                        &page.pool,
                        &page.rt,
                        &page.athlete,
                        &*page.links.on_toast,
                        new_ftp,
                        "suggestion",
                        "FTP check-in",
                    );
                }
            }),
            on_snooze: Rc::new(move |snooze_until| {
                if let Some(page) = snooze.upgrade() {
                    let pool = page.pool.clone();
                    page.write("Could not set the check-in aside", async move {
                        settings::set_ftp_check_in_snooze(&pool, &snooze_until).await
                    });
                }
            }),
        }
    }

    /// Do what the button beside Start says.
    fn act(self: &Rc<Self>, action: Action, button: &gtk::Button) {
        let day = self.date.get().format("%Y-%m-%d").to_string();
        let pool = self.pool.clone();
        match action {
            Action::OpenCalendar => (self.links.on_open_calendar)(),
            Action::SeePlan => (self.links.on_go_to_coaching)(),
            Action::Adjust(a) => super::calendar::actions::apply_easing(
                pool,
                &self.rt,
                a.entry_id,
                a.to_workout_id,
                a.to_name,
                Rc::clone(&self.links.on_toast),
                self.reloader(),
                None,
            ),
            Action::Schedule {
                workout_id,
                instead_of,
            } => {
                // Off until the reload, or a second press would schedule it twice.
                button.set_sensitive(false);
                self.write("Could not put that workout on your calendar", async move {
                    schedule(&pool, workout_id, instead_of, &day).await
                });
            }
            Action::Remove { workout_id } => {
                let page = Rc::downgrade(self);
                crate::ui::widgets::dialog::confirm_destructive(
                    button,
                    "Remove Today’s Workout?",
                    "It is taken off today’s calendar, so you can rest.",
                    "_Remove",
                    move || {
                        let Some(page) = page.upgrade() else { return };
                        let (pool, day) = (pool.clone(), day.clone());
                        page.write("Could not remove that workout", async move {
                            db::delete_today_calendar_entry(&pool, workout_id, &day).await
                        });
                    },
                );
            }
        }
    }

    /// Run a change to the calendar, say so if it failed, and show the day again.
    fn write(
        self: &Rc<Self>,
        failed: &'static str,
        change: impl std::future::Future<Output = anyhow::Result<()>> + Send + 'static,
    ) {
        let page = Rc::downgrade(self);
        crate::ui::spawn_to_main(&self.rt, change, move |result| {
            let Some(page) = page.upgrade() else { return };
            if let Err(e) = result {
                tracing::error!("{failed}: {e}");
                page.toast(failed);
            }
            page.reload();
        });
    }

    /// [`Self::reload`] as a callback that does not keep the page alive.
    fn reloader(self: &Rc<Self>) -> Rc<dyn Fn()> {
        let page = Rc::downgrade(self);
        Rc::new(move || {
            if let Some(page) = page.upgrade() {
                page.reload();
            }
        })
    }

    fn toast(&self, title: &str) {
        (self.links.on_toast)(adw::Toast::builder().title(title).timeout(5).build());
    }

    /// The first-run screen, which leads to the setup wizard.
    fn welcome(self: &Rc<Self>) -> adw::StatusPage {
        let start = gtk::Button::builder()
            .label("Get Started")
            .css_classes(["pill", "suggested-action"])
            .halign(gtk::Align::Center)
            .tooltip_text("Run the first-use setup wizard")
            .build();
        start.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |button| {
                super::onboarding::show(
                    button.root().and_downcast::<gtk::Window>().as_ref(),
                    page.pool.clone(),
                    page.rt.clone(),
                    page.after_setup(),
                );
            }
        ));
        adw::StatusPage::builder()
            .icon_name("media-playback-start-symbolic")
            .title("Welcome to Tour du Salon")
            .description(
                "Set up your profile and connect your services to get \
                 personalised training recommendations.",
            )
            .child(&start)
            .build()
    }

    /// What the wizard calls when it is done. It writes straight to the database, while every
    /// page, the workout engine and Preferences read the shared profile, so that is read
    /// again before the page is.
    fn after_setup(self: &Rc<Self>) -> Rc<dyn Fn()> {
        let page = Rc::downgrade(self);
        Rc::new(move || {
            let Some(page) = page.upgrade() else { return };
            let pool = page.pool.clone();
            let rt = page.rt.clone();
            crate::ui::spawn_to_main(
                &rt,
                async move { db::load_or_create_athlete(&pool).await },
                move |profile| {
                    match profile {
                        Ok(profile) => *page.athlete.borrow_mut() = profile,
                        Err(e) => tracing::error!("reloading profile after setup: {e}"),
                    }
                    page.reload();
                },
            );
        })
    }
}

/// Put a workout on `day`, in place of `instead_of` if there is one. The new one goes on
/// first: a failure in between leaves the rider with both rather than with neither.
async fn schedule(
    pool: &SqlitePool,
    workout_id: i64,
    instead_of: Option<i64>,
    day: &str,
) -> anyhow::Result<()> {
    db::schedule_workout(pool, workout_id, day, None).await?;
    if let Some(old) = instead_of.filter(|&old| old != workout_id) {
        db::delete_today_calendar_entry(pool, old, day).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::db::testing::{sample_workout, test_pool};

    #[tokio::test]
    async fn should_replace_only_what_it_was_told_to() {
        let pool = test_pool().await;
        let mut ids = Vec::new();
        for name in ["A", "B"] {
            let mut workout = sample_workout();
            workout.name = name.into();
            ids.push(db::save_workout(&pool, &workout).await.unwrap());
        }
        let today = |pool: SqlitePool| async move {
            db::load_today_entry(&pool, "2026-08-12")
                .await
                .unwrap()
                .map(|e| e.workout.name)
        };
        schedule(&pool, ids[0], None, "2026-08-12").await.unwrap();
        assert_eq!(today(pool.clone()).await.as_deref(), Some("A"));
        schedule(&pool, ids[1], Some(ids[0]), "2026-08-12")
            .await
            .unwrap();
        assert_eq!(today(pool.clone()).await.as_deref(), Some("B"));
        // Its own replacement: it must still be there.
        schedule(&pool, ids[1], Some(ids[1]), "2026-08-12")
            .await
            .unwrap();
        assert_eq!(today(pool.clone()).await.as_deref(), Some("B"));
    }
}
