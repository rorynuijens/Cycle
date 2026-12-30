use adw::prelude::*;
use sqlx::SqlitePool;
use std::cell::Cell;
use std::rc::Rc;

use crate::data::settings;
use crate::data::{db, keystore};

/// Show the first-use setup wizard as a modal `adw::Dialog`.
///
/// `on_complete` is called on the GTK main thread after the user finishes
/// all three steps and the `first_use_complete` flag is written to the DB.
pub fn show(
    parent: Option<&impl IsA<gtk::Widget>>,
    pool: SqlitePool,
    rt_handle: tokio::runtime::Handle,
    on_complete: Rc<dyn Fn()>,
) {
    let nav_view = adw::NavigationView::new();

    // content_height is not optional here: every page body lives in a
    // ScrolledWindow, which reports its *minimum* as its natural height, so a
    // dialog left to size itself collapses to a sliver. AdwDialog clamps this
    // down to the parent window on small screens, so an explicit height is safe.
    let dialog = adw::Dialog::builder()
        .title("Welcome to Tour du Salon")
        .content_width(480)
        .content_height(600)
        .build();
    dialog.set_child(Some(&nav_view));

    // ── Step 1: Athlete profile ───────────────────────────────────────────

    let profile_page_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();

    let profile_header = adw::HeaderBar::new();
    profile_page_box.append(&profile_header);

    let profile_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();

    let profile_clamp = adw::Clamp::builder()
        .maximum_size(440)
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(24)
        .margin_end(24)
        .build();

    let profile_content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .build();

    let welcome_label = gtk::Label::builder()
        .label("Let's get you set up. This takes about 2 minutes.")
        .halign(gtk::Align::Start)
        .wrap(true)
        .css_classes(["dim-label"])
        .build();
    profile_content.append(&welcome_label);

    // Load existing athlete row so we can pre-populate and save back correctly.
    let athlete = rt_handle
        .block_on(db::load_or_create_athlete(&pool))
        .unwrap_or_default();
    let athlete_id = Rc::new(Cell::new(athlete.id));

    // Identity group
    let identity_group = adw::PreferencesGroup::builder()
        .title("Your Profile")
        .build();

    let name_row = adw::EntryRow::builder().title("Your name").build();
    name_row.set_text(&athlete.name);
    identity_group.add(&name_row);

    // Performance group
    let perf_group = adw::PreferencesGroup::builder()
        .title("Performance")
        .description("You can update these any time in Preferences.")
        .build();

    let ftp_adj = gtk::Adjustment::new(athlete.ftp_watts as f64, 50.0, 2000.0, 1.0, 10.0, 0.0);
    let ftp_row = adw::SpinRow::new(Some(&ftp_adj), 1.0, 0);
    ftp_row.set_title("FTP");
    ftp_row.set_subtitle("Functional Threshold Power in watts");
    ftp_row.set_tooltip_text(Some(
        "Your FTP is the maximum power you can sustain for one hour",
    ));
    perf_group.add(&ftp_row);

    let weight_adj = gtk::Adjustment::new(athlete.weight_kg as f64, 30.0, 200.0, 0.5, 5.0, 0.0);
    let weight_row = adw::SpinRow::new(Some(&weight_adj), 1.0, 1);
    weight_row.set_title("Weight");
    weight_row.set_subtitle("Body weight in kg");
    weight_row.set_tooltip_text(Some("Used to calculate watts per kilogram"));
    perf_group.add(&weight_row);

    let hr_adj = gtk::Adjustment::new(athlete.max_hr as f64, 100.0, 250.0, 1.0, 5.0, 0.0);
    let hr_row = adw::SpinRow::new(Some(&hr_adj), 1.0, 0);
    hr_row.set_title("Max Heart Rate");
    hr_row.set_subtitle("Beats per minute");
    hr_row.set_tooltip_text(Some("Used to calculate heart rate zones"));
    perf_group.add(&hr_row);

    profile_content.append(&identity_group);
    profile_content.append(&perf_group);

    let next_profile_btn = gtk::Button::builder()
        .label("Next")
        .css_classes(["pill", "suggested-action"])
        .tooltip_text("Continue to Intervals.icu setup")
        .build();
    profile_content.append(&next_profile_btn);

    profile_clamp.set_child(Some(&profile_content));
    profile_scroll.set_child(Some(&profile_clamp));
    profile_page_box.append(&profile_scroll);

    let profile_nav_page = adw::NavigationPage::builder()
        .title("Your Profile")
        .tag("profile")
        .child(&profile_page_box)
        .build();

    // ── Step 2: Intervals.icu ─────────────────────────────────────────────

    let icu_page_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();

    let icu_header = adw::HeaderBar::new();
    icu_page_box.append(&icu_header);

    let icu_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();

    let icu_clamp = adw::Clamp::builder()
        .maximum_size(440)
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(24)
        .margin_end(24)
        .build();

    let icu_content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .build();

    let icu_desc = gtk::Label::builder()
        .label(
            "Connect Intervals.icu to sync your training history and wellness data. \
             This is optional — you can skip this step.",
        )
        .halign(gtk::Align::Start)
        .wrap(true)
        .css_classes(["dim-label"])
        .build();
    icu_content.append(&icu_desc);

    let icu_group = adw::PreferencesGroup::builder()
        .title("Intervals.icu")
        .build();

    let icu_key_row = adw::PasswordEntryRow::builder().title("API Key").build();
    let icu_id_row = adw::EntryRow::builder()
        .title("Athlete ID")
        .show_apply_button(false)
        .build();

    // Pre-populate
    if let Ok(Some(v)) = keystore::get_secret(keystore::KEY_INTERVALS_API) {
        icu_key_row.set_text(&v);
    }
    if let Ok(intervals) = rt_handle.block_on(settings::load_intervals(&pool)) {
        icu_id_row.set_text(&intervals.athlete_id);
    }

    icu_group.add(&icu_key_row);
    icu_group.add(&icu_id_row);
    icu_content.append(&icu_group);

    let icu_btn_row = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .homogeneous(true)
        .build();

    let skip_icu_btn = gtk::Button::builder()
        .label("Skip")
        .css_classes(["pill"])
        .tooltip_text("Skip Intervals.icu setup for now")
        .build();
    let next_icu_btn = gtk::Button::builder()
        .label("Next")
        .css_classes(["pill", "suggested-action"])
        .tooltip_text("Continue to AI provider setup")
        .build();
    icu_btn_row.append(&skip_icu_btn);
    icu_btn_row.append(&next_icu_btn);
    icu_content.append(&icu_btn_row);

    icu_clamp.set_child(Some(&icu_content));
    icu_scroll.set_child(Some(&icu_clamp));
    icu_page_box.append(&icu_scroll);

    let icu_nav_page = adw::NavigationPage::builder()
        .title("Intervals.icu")
        .tag("intervals")
        .child(&icu_page_box)
        .build();

    // ── Step 3: AI provider ───────────────────────────────────────────────

    let ai_page_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();

    let ai_header = adw::HeaderBar::new();
    ai_page_box.append(&ai_header);

    let ai_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();

    let ai_clamp = adw::Clamp::builder()
        .maximum_size(440)
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(24)
        .margin_end(24)
        .build();

    let ai_content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .build();

    let ai_desc = gtk::Label::builder()
        .label(
            "Add an Anthropic API key to get personalised coaching suggestions and \
             morning briefings. Your key is stored only on this device. This step is optional.",
        )
        .halign(gtk::Align::Start)
        .wrap(true)
        .css_classes(["dim-label"])
        .build();
    ai_content.append(&ai_desc);

    let ai_group = adw::PreferencesGroup::builder()
        .title("Your AI Provider")
        .build();

    let ai_key_row = adw::PasswordEntryRow::builder().title("API Key").build();

    // Pre-populate
    if let Ok(Some(v)) = keystore::get_secret(keystore::KEY_ANTHROPIC) {
        ai_key_row.set_text(&v);
    }

    ai_group.add(&ai_key_row);
    ai_content.append(&ai_group);

    let ai_btn_row = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .homogeneous(true)
        .build();

    let skip_ai_btn = gtk::Button::builder()
        .label("Skip")
        .css_classes(["pill"])
        .tooltip_text("Skip AI setup for now")
        .build();
    let finish_btn = gtk::Button::builder()
        .label("Get Started")
        .css_classes(["pill", "suggested-action"])
        .tooltip_text("Finish setup and start using Tour du Salon")
        .build();
    ai_btn_row.append(&skip_ai_btn);
    ai_btn_row.append(&finish_btn);
    ai_content.append(&ai_btn_row);

    ai_clamp.set_child(Some(&ai_content));
    ai_scroll.set_child(Some(&ai_clamp));
    ai_page_box.append(&ai_scroll);

    let ai_nav_page = adw::NavigationPage::builder()
        .title("AI Provider")
        .tag("ai")
        .child(&ai_page_box)
        .build();

    // ── Persistence ───────────────────────────────────────────────────────
    //
    // Saving must not hang off any one button. AdwDialog can be dismissed with
    // Escape or the close button, and until this was split out that threw away
    // everything the rider had typed. Each step's writes live in an Rc closure
    // so both the step button and the dialog's `closed` signal can run them.

    let save_profile: Rc<dyn Fn()> = {
        let pool_p = pool.clone();
        let rt_p = rt_handle.clone();
        // The wizard never asks for resting HR, so carry the stored value
        // through instead of clobbering it with a literal.
        let resting_hr = athlete.resting_hr;
        Rc::new(move || {
            let id = athlete_id.get();
            if id == 0 {
                // load_or_create_athlete failed during construction. UPDATE ...
                // WHERE id = 0 matches nothing and still returns Ok, so without
                // this guard the save is a silent no-op.
                tracing::error!("onboarding: no athlete row, profile not saved");
                return;
            }

            // A SpinRow only writes typed text back to its adjustment on
            // activate or focus-out. Reading the adjustment straight after a
            // click therefore returns the *previous* value and silently saves
            // the wrong number. update() forces the pending text through first.
            ftp_row.update();
            weight_row.update();
            hr_row.update();

            let name_val = name_row.text().trim().to_string();
            let updated = crate::data::athlete::AthleteProfile {
                id,
                name: if name_val.is_empty() {
                    "Athlete".to_string()
                } else {
                    name_val
                },
                ftp_watts: ftp_row.value() as u32,
                weight_kg: weight_row.value() as f32,
                max_hr: hr_row.value() as u32,
                resting_hr,
            };

            let p = pool_p.clone();
            rt_p.spawn(async move {
                if let Err(e) = db::update_athlete(&p, &updated).await {
                    tracing::error!("onboarding update_athlete: {e}");
                }
            });
        })
    };

    let save_icu: Rc<dyn Fn()> = {
        let pool_i = pool.clone();
        let rt_i = rt_handle.clone();
        Rc::new(move || {
            let key = icu_key_row.text().trim().to_string();
            if !key.is_empty() {
                if let Err(e) = keystore::set_secret(keystore::KEY_INTERVALS_API, &key) {
                    tracing::error!("save intervals.api_key failed: {e}");
                } else {
                    tracing::debug!("Intervals.icu API key saved (not logged)");
                }
            }

            let id = icu_id_row.text().trim().to_string();
            let p = pool_i.clone();
            rt_i.spawn(async move {
                if let Err(e) = settings::set_intervals_athlete_id(&p, &id).await {
                    tracing::error!("save intervals.athlete_id failed: {e}");
                }
            });
        })
    };

    let save_ai: Rc<dyn Fn()> = Rc::new(move || {
        let key = ai_key_row.text().trim().to_string();
        if !key.is_empty() {
            if let Err(e) = keystore::set_secret(keystore::KEY_ANTHROPIC, &key) {
                tracing::error!("save anthropic.api_key failed: {e}");
            } else {
                tracing::debug!("AI provider API key saved (not logged)");
            }
        }
    });

    // ── Wire pages into NavigationView ────────────────────────────────────

    nav_view.add(&profile_nav_page);
    // icu_nav_page and ai_nav_page are pushed on demand

    // Set once the wizard completes normally, so the dismissal handler does not
    // repeat writes the finish path has already made.
    let finished = Rc::new(Cell::new(false));

    // Next from profile → save, push intervals page
    {
        // Weak: these buttons are inside the navigation view (CLAUDE.md §2.4).
        let nav = nav_view.clone();
        let icu_page = icu_nav_page.clone();
        let save = Rc::clone(&save_profile);
        next_profile_btn.connect_clicked(glib::clone!(
            #[weak]
            nav,
            move |_| {
                save();
                nav.push(&icu_page);
            }
        ));
    }

    // Skip intervals → push AI page directly
    {
        let nav = nav_view.clone();
        let ai_page = ai_nav_page.clone();
        skip_icu_btn.connect_clicked(glib::clone!(
            #[weak]
            nav,
            move |_| {
                nav.push(&ai_page);
            }
        ));
    }

    // Next from intervals → save, push AI page
    {
        let nav = nav_view.clone();
        let ai_page = ai_nav_page.clone();
        let save = Rc::clone(&save_icu);
        next_icu_btn.connect_clicked(glib::clone!(
            #[weak]
            nav,
            move |_| {
                save();
                nav.push(&ai_page);
            }
        ));
    }

    // Finish handler — shared by both Skip AI and Get Started
    let finish = {
        let pool_f = pool.clone();
        let rt_f = rt_handle.clone();
        let on_complete_f = Rc::clone(&on_complete);
        let save_ai_f = Rc::clone(&save_ai);
        let finished_f = Rc::clone(&finished);
        // Weak: both buttons that reach this closure are inside the dialog
        // (CLAUDE.md §2.4).
        Rc::new(glib::clone!(
            #[weak]
            dialog,
            move |store_key: bool| {
                if store_key {
                    save_ai_f();
                }
                finished_f.set(true);

                let p = pool_f.clone();
                let rt = rt_f.clone();
                rt.spawn(async move {
                    if let Err(e) = settings::mark_first_use_complete(&p).await {
                        tracing::error!("mark_first_use_complete failed: {e}");
                    }
                });

                dialog.close();
                on_complete_f();
            }
        ))
    };

    let finish_skip = Rc::clone(&finish);
    skip_ai_btn.connect_clicked(move |_| {
        finish_skip(false);
    });

    finish_btn.connect_clicked(move |_| {
        finish(true);
    });

    // Dismissing the wizard keeps whatever was entered. first_use_complete is
    // deliberately NOT set here — the rider did not finish, so the dashboard
    // should still offer the wizard next time.
    {
        let save_profile_c = Rc::clone(&save_profile);
        let save_icu_c = Rc::clone(&save_icu);
        let save_ai_c = Rc::clone(&save_ai);
        let finished_c = Rc::clone(&finished);
        // The handler is owned by the dialog, so it must not capture the dialog
        // back — that is the leak described in CLAUDE.md §2.4.
        dialog.connect_closed(move |_| {
            if finished_c.get() {
                return;
            }
            save_profile_c();
            save_icu_c();
            save_ai_c();
        });
    }

    // Present
    dialog.present(parent);
}
