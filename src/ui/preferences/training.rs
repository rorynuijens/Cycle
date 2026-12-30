//! The Training page: how the trainer responds during a ride.
//!
//! Both settings take effect immediately on the running engine as well as being
//! stored, so a change can be felt without restarting the ride.

use adw::prelude::*;
use gtk::glib;
use sqlx::SqlitePool;
use std::cell::Cell;
use std::rc::Rc;

use crate::data::atmosphere::{TimeOfDay, Weather};
use crate::data::biome::{Scenery, WorldLook};
use crate::data::rider::Part;
use crate::data::session::{DataSource, SensorChoice};
use crate::data::settings::{self, AmbientSound, TrainingSettings};
use crate::training::gearing::{Cassette, Drivetrain, CHAINRING_TEETH, COG_TEETH};
use crate::ui::spawn_write;
use crate::ui::widgets::rider_preview::RiderPreview;

/// Build the Training page.
#[allow(clippy::too_many_arguments)] // preferences window wiring
pub fn build(
    settings: &TrainingSettings,
    workout_look: WorldLook,
    ambient: AmbientSound,
    drivetrain: Drivetrain,
    pool: SqlitePool,
    rt_handle: tokio::runtime::Handle,
    on_erg_rate_changed: impl Fn(u32) + 'static,
    on_sim_changed: impl Fn(u32, u32) + 'static,
    on_cues_changed: impl Fn(bool) + 'static,
    on_auto_pause_changed: impl Fn(bool) + 'static,
    on_sensors_changed: impl Fn(SensorChoice) + 'static,
    on_drivetrain_changed: impl Fn(Drivetrain) + 'static,
) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::builder()
        .title("Training")
        .icon_name("media-playback-start-symbolic")
        .build();

    let cues_group = adw::PreferencesGroup::builder()
        .title("During a Ride")
        .build();
    let cues_row = adw::SwitchRow::builder()
        .title("Interval Cues")
        .subtitle("Which rep you are on, how many are left and how to ride it, on the page and the 3D road")
        .active(settings.interval_cues)
        .build();
    cues_group.add(&cues_row);
    let auto_pause_row = adw::SwitchRow::builder()
        .title("Auto-Pause")
        .subtitle(
            "Pause after 10 seconds without pedalling, and carry on after \
             10 seconds of pedalling again",
        )
        .active(settings.auto_pause)
        .build();
    cues_group.add(&auto_pause_row);
    page.add(&cues_group);

    page.add(&sensors_group(
        settings.sensors,
        pool.clone(),
        rt_handle.clone(),
        on_sensors_changed,
    ));

    let erg_group = adw::PreferencesGroup::builder()
        .title("ERG Mode")
        .description(
            "Controls how quickly the trainer adjusts to a new power target. \
             Lower values feel smoother; set to 0 for an instant step change.",
        )
        .build();
    let ramp_adj = gtk::Adjustment::new(settings.erg_ramp_rate as f64, 0.0, 100.0, 1.0, 5.0, 0.0);
    let ramp_row = adw::SpinRow::new(Some(&ramp_adj), 1.0, 0);
    ramp_row.set_title("Ramp Rate");
    ramp_row.set_subtitle("Watts per second (0 = instant)");
    erg_group.add(&ramp_row);
    page.add(&erg_group);

    let sim_group = adw::PreferencesGroup::builder()
        .title("SIM Mode")
        .description(
            "How road gradients from a GPX route reach the trainer. \
             Lower the difficulty if steep climbs force you out of gears.",
        )
        .build();
    let difficulty_adj = gtk::Adjustment::new(
        settings.sim_difficulty_pct as f64,
        0.0,
        100.0,
        5.0,
        10.0,
        0.0,
    );
    let difficulty_row = adw::SpinRow::new(Some(&difficulty_adj), 5.0, 0);
    difficulty_row.set_title("Trainer Difficulty");
    difficulty_row.set_subtitle("Percentage of the real gradient sent to the trainer");
    sim_group.add(&difficulty_row);

    let max_grade_adj = gtk::Adjustment::new(
        settings.sim_max_gradient_pct as f64,
        5.0,
        20.0,
        1.0,
        5.0,
        0.0,
    );
    let max_grade_row = adw::SpinRow::new(Some(&max_grade_adj), 1.0, 0);
    max_grade_row.set_title("Maximum Gradient");
    max_grade_row.set_subtitle("Climbs steeper than this are capped (%)");
    sim_group.add(&max_grade_row);
    page.add(&sim_group);

    page.add(&drivetrain_group(
        drivetrain,
        pool.clone(),
        rt_handle.clone(),
        on_drivetrain_changed,
    ));

    // Read when each workout opens, so a change here waits for the next one:
    // the world is built once, as the ride starts.
    let world_group = adw::PreferencesGroup::builder()
        .title("3D World")
        .description(
            "The road a workout is ridden along in 3D climbs through the hard \
             intervals. It is only scenery: the trainer still holds the target.",
        )
        .build();
    let labels: Vec<&str> = Scenery::CHOICES.iter().map(|s| s.label()).collect();
    let scenery_row = adw::ComboRow::builder()
        .title("Workout Scenery")
        .subtitle("Routes keep the scenery picked for each of them")
        .model(&gtk::StringList::new(&labels))
        .selected(
            Scenery::CHOICES
                .iter()
                .position(|s| *s == workout_look.scenery)
                .unwrap_or(0) as u32,
        )
        .build();
    world_group.add(&scenery_row);
    let time_labels: Vec<&str> = TimeOfDay::CHOICES.iter().map(|t| t.label()).collect();
    let time_row = adw::ComboRow::builder()
        .title("Workout Time of Day")
        .subtitle("Routes keep the time picked for each of them")
        .model(&gtk::StringList::new(&time_labels))
        .selected(
            TimeOfDay::CHOICES
                .iter()
                .position(|t| *t == workout_look.conditions.time)
                .unwrap_or(0) as u32,
        )
        .build();
    world_group.add(&time_row);
    let weather_labels: Vec<&str> = Weather::CHOICES.iter().map(|w| w.label()).collect();
    let weather_row = adw::ComboRow::builder()
        .title("Workout Weather")
        .subtitle("Routes keep the weather picked for each of them")
        .model(&gtk::StringList::new(&weather_labels))
        .selected(
            Weather::CHOICES
                .iter()
                .position(|w| *w == workout_look.conditions.weather)
                .unwrap_or(0) as u32,
        )
        .build();
    world_group.add(&weather_row);
    let animals_row = adw::SwitchRow::builder()
        .title("Animals")
        .subtitle("Herds, birds and animal encounters, on every route and workout")
        .active(workout_look.animals)
        .build();
    world_group.add(&animals_row);
    page.add(&world_group);

    // Stored as each row changes; the 3D view takes it up as the next ride
    // starts, as it does the scenery.
    let rider_group = adw::PreferencesGroup::builder()
        .title("Your Rider")
        .description(
            "How you look on the 3D road, on every route and workout, from your \
             next ride on.",
        )
        .build();
    let look = Rc::new(Cell::new(workout_look.rider));
    let preview = RiderPreview::new(look.get().avatar());
    rider_group.add(
        &gtk::ListBoxRow::builder()
            .activatable(false)
            .selectable(false)
            .child(preview.widget())
            .build(),
    );
    let preview = Rc::new(preview);
    for part in Part::ALL {
        let labels: Vec<&str> = part.choices().iter().map(|c| c.label).collect();
        let row = adw::ComboRow::builder()
            .title(part.label())
            .model(&gtk::StringList::new(&labels))
            .selected(look.get().pick(part) as u32)
            .build();
        rider_group.add(&row);
        let look = Rc::clone(&look);
        let preview = Rc::clone(&preview);
        let pool = pool.clone();
        let rt_handle = rt_handle.clone();
        row.connect_selected_notify(move |row| {
            let next = look.get().with(part, row.selected() as usize);
            if next == look.get() {
                return;
            }
            look.set(next);
            preview.set_avatar(next.avatar());
            spawn_write(
                &rt_handle,
                &pool,
                "your rider's look",
                move |pool| async move { settings::set_rider_part(&pool, &next, part).await },
            );
        });
    }
    page.add(&rider_group);

    // Heard at once: the player is told as the row changes, and the value is
    // stored after the slider settles.
    let sound_group = adw::PreferencesGroup::builder().title("Sound").build();
    let ambient_row = adw::SwitchRow::builder()
        .title("Ambient Sound")
        .subtitle("Birds, wind and animals of the land the 3D road passes through")
        .active(ambient.on)
        .build();
    sound_group.add(&ambient_row);
    let volume_scale = gtk::Scale::builder()
        .orientation(gtk::Orientation::Horizontal)
        .adjustment(&gtk::Adjustment::new(
            ambient.volume_pct.min(100) as f64,
            0.0,
            100.0,
            5.0,
            10.0,
            0.0,
        ))
        .draw_value(false)
        .hexpand(true)
        .valign(gtk::Align::Center)
        .tooltip_text("Ambient sound volume")
        .build();
    volume_scale.update_property(&[gtk::accessible::Property::Label("Ambient sound volume")]);
    let volume_row = adw::ActionRow::builder()
        .title("Volume")
        .sensitive(ambient.on)
        .build();
    volume_row.add_suffix(&volume_scale);
    sound_group.add(&volume_row);
    page.add(&sound_group);

    let ambient_now = Rc::new(std::cell::Cell::new(ambient));
    let tell_player = |a: AmbientSound| {
        if let Some(player) = crate::audio::get() {
            player.set_volume(a.level());
        }
    };
    {
        let pool = pool.clone();
        let rt_handle = rt_handle.clone();
        let ambient_now = Rc::clone(&ambient_now);
        let volume_row = volume_row.clone();
        ambient_row.connect_active_notify(move |row| {
            let on = row.is_active();
            volume_row.set_sensitive(on);
            let a = AmbientSound {
                on,
                ..ambient_now.get()
            };
            ambient_now.set(a);
            tell_player(a);
            spawn_write(
                &rt_handle,
                &pool,
                "the ambient sound setting",
                move |pool| async move { settings::set_ambient_on(&pool, on).await },
            );
        });
    }
    {
        let pool = pool.clone();
        let rt_handle = rt_handle.clone();
        let pending: Rc<std::cell::Cell<Option<glib::SourceId>>> = Rc::default();
        volume_scale.connect_value_changed(move |scale| {
            let percent = scale.value().round().clamp(0.0, 100.0) as u32;
            let a = AmbientSound { volume_pct: percent, ..ambient_now.get() };
            ambient_now.set(a);
            tell_player(a);
            // One write once the slider rests, not one per step of a drag.
            if let Some(id) = pending.take() {
                id.remove();
            }
            let pool = pool.clone();
            let rt_handle = rt_handle.clone();
            let pending_done = Rc::clone(&pending);
            pending.set(Some(glib::timeout_add_local_once(
                std::time::Duration::from_millis(400),
                move || {
                    pending_done.set(None);
                    spawn_write(
                        &rt_handle,
                        &pool,
                        "the ambient sound volume",
                        move |pool| async move { settings::set_ambient_volume(&pool, percent).await },
                    );
                },
            )));
        });
    }

    {
        let pool = pool.clone();
        let rt_handle = rt_handle.clone();
        scenery_row.connect_selected_notify(move |row| {
            let Some(&picked) = Scenery::CHOICES.get(row.selected() as usize) else {
                return;
            };
            spawn_write(
                &rt_handle,
                &pool,
                "the workout scenery",
                move |pool| async move { settings::set_workout_scenery(&pool, picked).await },
            );
        });
    }
    {
        let pool = pool.clone();
        let rt_handle = rt_handle.clone();
        time_row.connect_selected_notify(move |row| {
            let Some(&picked) = TimeOfDay::CHOICES.get(row.selected() as usize) else {
                return;
            };
            spawn_write(
                &rt_handle,
                &pool,
                "the workout time of day",
                move |pool| async move { settings::set_workout_time_of_day(&pool, picked).await },
            );
        });
    }
    {
        let pool = pool.clone();
        let rt_handle = rt_handle.clone();
        weather_row.connect_selected_notify(move |row| {
            let Some(&picked) = Weather::CHOICES.get(row.selected() as usize) else {
                return;
            };
            spawn_write(
                &rt_handle,
                &pool,
                "the workout weather",
                move |pool| async move { settings::set_workout_weather(&pool, picked).await },
            );
        });
    }
    {
        let pool = pool.clone();
        let rt_handle = rt_handle.clone();
        animals_row.connect_active_notify(move |row| {
            let on = row.is_active();
            spawn_write(
                &rt_handle,
                &pool,
                "the animals setting",
                move |pool| async move { settings::set_animals_3d(&pool, on).await },
            );
        });
    }

    {
        let pool = pool.clone();
        let rt_handle = rt_handle.clone();
        cues_row.connect_active_notify(move |row| {
            let on = row.is_active();
            on_cues_changed(on);
            spawn_write(
                &rt_handle,
                &pool,
                "the interval cues setting",
                move |pool| async move { settings::set_interval_cues(&pool, on).await },
            );
        });
    }

    {
        let pool = pool.clone();
        let rt_handle = rt_handle.clone();
        auto_pause_row.connect_active_notify(move |row| {
            let on = row.is_active();
            on_auto_pause_changed(on);
            spawn_write(
                &rt_handle,
                &pool,
                "the auto-pause setting",
                move |pool| async move { settings::set_auto_pause(&pool, on).await },
            );
        });
    }

    {
        let pool = pool.clone();
        let rt_handle = rt_handle.clone();
        ramp_row.connect_value_notify(move |row| {
            let rate = row.value() as u32;
            on_erg_rate_changed(rate);
            spawn_write(
                &rt_handle,
                &pool,
                "the ERG ramp rate",
                move |pool| async move { settings::set_erg_ramp_rate(&pool, rate).await },
            );
        });
    }

    // Both SIM rows report the pair, so the ride loop takes a single update.
    let on_sim_changed: Rc<dyn Fn(u32, u32)> = Rc::new(on_sim_changed);
    let apply_sim: Rc<dyn Fn(u32, u32)> = {
        let on_sim_changed = Rc::clone(&on_sim_changed);
        let pool = pool.clone();
        let rt_handle = rt_handle.clone();
        Rc::new(move |difficulty, max_gradient| {
            on_sim_changed(difficulty, max_gradient);
            spawn_write(
                &rt_handle,
                &pool,
                "the SIM difficulty",
                move |pool| async move {
                    settings::set_sim_difficulty_pct(&pool, difficulty as f32).await
                },
            );
            spawn_write(
                &rt_handle,
                &pool,
                "the maximum gradient",
                move |pool| async move {
                    settings::set_sim_max_gradient_pct(&pool, max_gradient as f32).await
                },
            );
        })
    };

    // Weak: each row reads the other, and strong both would never go (CLAUDE.md §2.4).
    {
        let apply = Rc::clone(&apply_sim);
        let max_grade_row = max_grade_row.clone();
        difficulty_row.connect_value_notify(glib::clone!(
            #[weak]
            max_grade_row,
            move |row| {
                apply(row.value() as u32, max_grade_row.value() as u32);
            }
        ));
    }
    {
        let apply = Rc::clone(&apply_sim);
        let difficulty_row = difficulty_row.clone();
        max_grade_row.connect_value_notify(glib::clone!(
            #[weak]
            difficulty_row,
            move |row| {
                apply(difficulty_row.value() as u32, row.value() as u32);
            }
        ));
    }

    page
}

/// Where power and cadence come from, when both the trainer and a sensor send them. Applies
/// to a ride already under way.
fn sensors_group(
    sensors: SensorChoice,
    pool: SqlitePool,
    rt_handle: tokio::runtime::Handle,
    on_changed: impl Fn(SensorChoice) + 'static,
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Sensors")
        .description(
            "Which device each reading comes from. If it goes quiet, the other takes over \
             until it is back. The trainer always sets the resistance.",
        )
        .build();

    // The labels follow the order of `DataSource::CHOICES`.
    let row = |title: &str, subtitle: &str, sensor: &str, chosen: DataSource| {
        adw::ComboRow::builder()
            .title(title)
            .subtitle(subtitle)
            .model(&gtk::StringList::new(&["Trainer", sensor]))
            .selected(
                DataSource::CHOICES
                    .iter()
                    .position(|c| *c == chosen)
                    .unwrap_or(0) as u32,
            )
            .build()
    };
    let power_row = row(
        "Power",
        "A power meter shows a 3-second average",
        "Power Meter",
        sensors.power,
    );
    let cadence_row = row(
        "Cadence",
        "The sensor is your pedals or a cadence sensor",
        "Sensor",
        sensors.cadence,
    );
    group.add(&power_row);
    group.add(&cadence_row);

    let chosen = Rc::new(Cell::new(sensors));
    let on_changed = Rc::new(on_changed);
    {
        let chosen = Rc::clone(&chosen);
        let on_changed = Rc::clone(&on_changed);
        let (pool, rt_handle) = (pool.clone(), rt_handle.clone());
        power_row.connect_selected_notify(move |row| {
            let Some(&power) = DataSource::CHOICES.get(row.selected() as usize) else {
                return;
            };
            chosen.set(SensorChoice {
                power,
                ..chosen.get()
            });
            on_changed(chosen.get());
            spawn_write(
                &rt_handle,
                &pool,
                "the power source",
                move |pool| async move { settings::set_power_source(&pool, power).await },
            );
        });
    }
    cadence_row.connect_selected_notify(move |row| {
        let Some(&cadence) = DataSource::CHOICES.get(row.selected() as usize) else {
            return;
        };
        chosen.set(SensorChoice {
            cadence,
            ..chosen.get()
        });
        on_changed(chosen.get());
        spawn_write(
            &rt_handle,
            &pool,
            "the cadence source",
            move |pool| async move { settings::set_cadence_source(&pool, cadence).await },
        );
    });

    group
}

/// What the Trainer Cog row says when it has nothing to complain about.
const TRAINER_COG_SUBTITLE: &str = "Teeth on your trainer's own cog; a Zwift Cog has 14";

/// The drivetrain the virtual gears are cut from. Stored as a row changes, and read when the
/// next ride starts. A combination the trainer cannot be told about is not stored: the Trainer
/// Cog row says why, and the rows keep what was typed so it can be put right.
fn drivetrain_group(
    drivetrain: Drivetrain,
    pool: SqlitePool,
    rt_handle: tokio::runtime::Handle,
    on_changed: impl Fn(Drivetrain) + 'static,
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Drivetrain")
        .description(
            "The gears you shift through with the Di2 buttons are cut from these. The front \
             ring is shifted on the bike and the app never touches it, so enter the one you \
             ride. From your next ride on.",
        )
        .build();

    let chainring_adj = gtk::Adjustment::new(
        drivetrain.chainring as f64,
        *CHAINRING_TEETH.start() as f64,
        *CHAINRING_TEETH.end() as f64,
        1.0,
        5.0,
        0.0,
    );
    let chainring_row = adw::SpinRow::new(Some(&chainring_adj), 1.0, 0);
    chainring_row.set_title("Chainring");
    chainring_row.set_subtitle("Teeth on the ring you ride");
    group.add(&chainring_row);

    let cassette_labels: Vec<&str> = Cassette::CHOICES.iter().map(|c| c.label()).collect();
    let cassette_row = adw::ComboRow::builder()
        .title("Cassette")
        .model(&gtk::StringList::new(&cassette_labels))
        .selected(
            Cassette::CHOICES
                .iter()
                .position(|c| *c == drivetrain.cassette)
                .unwrap_or(0) as u32,
        )
        .build();
    group.add(&cassette_row);

    let cog_adj = gtk::Adjustment::new(
        drivetrain.reference_cog as f64,
        *COG_TEETH.start() as f64,
        *COG_TEETH.end() as f64,
        1.0,
        5.0,
        0.0,
    );
    let cog_row = adw::SpinRow::new(Some(&cog_adj), 1.0, 0);
    cog_row.set_title("Trainer Cog");
    cog_row.set_subtitle(TRAINER_COG_SUBTITLE);
    group.add(&cog_row);

    // What the rows show, and what was last stored: they differ while the rows hold a
    // drivetrain that was refused.
    let shown = Rc::new(Cell::new(drivetrain));
    let saved = Rc::new(Cell::new(drivetrain));
    // Weak, since the handlers below hang on the rows: a strong copy would be a cycle.
    let cog_row_weak = cog_row.downgrade();
    let on_changed = Rc::new(on_changed);
    let apply = Rc::new(move |next: Drivetrain| {
        let Some(cog_row) = cog_row_weak.upgrade() else {
            return;
        };
        match next.gearing() {
            Ok(_) => {
                cog_row.set_subtitle(TRAINER_COG_SUBTITLE);
                cog_row.remove_css_class("error");
                if next == saved.get() {
                    return;
                }
                saved.set(next);
                on_changed(next);
                spawn_write(
                    &rt_handle,
                    &pool,
                    "your drivetrain",
                    move |pool| async move { settings::set_drivetrain(&pool, &next).await },
                );
            }
            Err(e) => {
                cog_row.set_subtitle(&e.to_string());
                cog_row.add_css_class("error");
            }
        }
    });

    {
        let shown = Rc::clone(&shown);
        let apply = Rc::clone(&apply);
        chainring_row.connect_value_notify(move |row| {
            shown.set(Drivetrain {
                chainring: row.value() as u8,
                ..shown.get()
            });
            apply(shown.get());
        });
    }
    {
        let shown = Rc::clone(&shown);
        let apply = Rc::clone(&apply);
        cassette_row.connect_selected_notify(move |row| {
            let Some(cassette) = Cassette::CHOICES.get(row.selected() as usize) else {
                return;
            };
            shown.set(Drivetrain {
                cassette: *cassette,
                ..shown.get()
            });
            apply(shown.get());
        });
    }
    {
        let shown = Rc::clone(&shown);
        let apply = Rc::clone(&apply);
        cog_row.connect_value_notify(move |row| {
            shown.set(Drivetrain {
                reference_cog: row.value() as u8,
                ..shown.get()
            });
            apply(shown.get());
        });
    }

    group
}
