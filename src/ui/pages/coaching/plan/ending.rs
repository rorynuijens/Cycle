//! Ending a plan, and clearing up workouts that ended plans left behind.

use adw::prelude::*;
use chrono::{Local, NaiveDate};
use std::rc::Rc;

use super::PlanCard;
use crate::data::db;

impl PlanCard {
    pub(super) fn connect_end(self: &Rc<Self>) {
        let pool = self.pool.clone();
        let rt_handle = self.rt_handle.clone();
        let on_toast = Rc::clone(&self.on_toast);
        let card = Rc::clone(self);
        self.end_btn.connect_clicked(move |btn| {
            let Some(id) = *card.program_id.borrow() else {
                return;
            };

            let dialog = adw::AlertDialog::new(
                Some("End this program?"),
                Some(
                    "This program's upcoming workouts are removed from your calendar. \
                     Rides you have done, and earlier days, stay.",
                ),
            );
            dialog.add_response("cancel", "Cancel");
            dialog.add_response("end", "End Program");
            dialog.set_response_appearance("end", adw::ResponseAppearance::Destructive);
            dialog.set_close_response("cancel");

            let pool = pool.clone();
            let rt_handle = rt_handle.clone();
            let on_toast = Rc::clone(&on_toast);
            let card = Rc::clone(&card);

            dialog.connect_response(None, move |_, response| {
                if response != "end" {
                    return;
                }
                let pool_write = pool.clone();
                let card = Rc::clone(&card);
                let on_toast = Rc::clone(&on_toast);

                crate::ui::spawn_to_main(
                    &rt_handle,
                    async move {
                        db::end_program(&pool_write, id, Local::now().date_naive()).await
                    },
                    move |result| {
                        match result {
                            Ok(removed) => {
                                card.reload();
                                on_toast(
                                    adw::Toast::builder()
                                        .title(match removed {
                                            0 => "Program ended".to_string(),
                                            1 => "Program ended — 1 workout removed".to_string(),
                                            n => format!("Program ended — {n} workouts removed"),
                                        })
                                        .build(),
                                );
                            }
                            Err(e) => {
                                tracing::error!("ending the program: {e}");
                                on_toast(
                                    adw::Toast::builder()
                                        .title("Could not end the program")
                                        .timeout(5)
                                        .build(),
                                );
                            }
                        };
                    },
                );
            });

            dialog.present(Some(btn));
        });
    }

    /// Show or hide the leftover banner for what the last reload found.
    pub(super) fn render_leftovers(&self, leftovers: Option<(NaiveDate, NaiveDate, i64)>) {
        match leftovers {
            Some((_, _, count)) => {
                self.leftover_banner.set_title(&leftover_title(count));
                self.leftover_banner.set_revealed(true);
            }
            None => self.leftover_banner.set_revealed(false),
        }
    }

    /// Ask, then clear the leftovers. Counted again at the moment of asking so
    /// the dialog states what will actually go.
    pub(super) fn connect_leftovers(self: &Rc<Self>) {
        let pool = self.pool.clone();
        let rt_handle = self.rt_handle.clone();
        let on_toast = Rc::clone(&self.on_toast);
        let card = Rc::clone(self);
        self.leftover_banner.connect_button_clicked(move |banner| {
            let today = Local::now().date_naive();
            let pool_read = pool.clone();
            let pool = pool.clone();
            let rt = rt_handle.clone();
            let on_toast = Rc::clone(&on_toast);
            let card = Rc::clone(&card);
            let banner = banner.clone();
            crate::ui::spawn_to_main(
                &rt_handle,
                async move { db::leftover_entry_span(&pool_read, today).await },
                move |result| {
                    let (first, last, count) = match result {
                        Ok(Some(span)) => span,
                        Ok(None) => {
                            card.reload();
                            return;
                        }
                        Err(e) => {
                            tracing::error!("counting leftover workouts: {e}");
                            on_toast(
                                adw::Toast::builder()
                                    .title("Could not read your calendar")
                                    .timeout(5)
                                    .build(),
                            );
                            return;
                        }
                    };
                    let dialog = adw::AlertDialog::new(
                        Some(&leftover_heading(count)),
                        Some(&format!(
                            "They run from {} to {} and belong to programs you have ended. \
                             Rides you have done, earlier days, and workouts you scheduled \
                             yourself stay.",
                            first.format("%-d %B"),
                            last.format("%-d %B %Y")
                        )),
                    );
                    dialog.add_response("cancel", "Cancel");
                    dialog.add_response("remove", "_Remove");
                    dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
                    dialog.set_close_response("cancel");
                    dialog.connect_response(None, move |_, response| {
                        if response != "remove" {
                            return;
                        }
                        let pool = pool.clone();
                        let card = Rc::clone(&card);
                        let on_toast = Rc::clone(&on_toast);
                        crate::ui::spawn_to_main(
                            &rt,
                            async move { db::remove_leftover_entries(&pool, today).await },
                            move |result| {
                                match result {
                                    Ok(removed) => on_toast(
                                        adw::Toast::builder()
                                            .title(removed_message(removed))
                                            .build(),
                                    ),
                                    Err(e) => {
                                        tracing::error!("removing leftover workouts: {e}");
                                        on_toast(
                                            adw::Toast::builder()
                                                .title("Could not remove the workouts")
                                                .timeout(5)
                                                .build(),
                                        );
                                    }
                                }
                                card.reload();
                            },
                        );
                    });
                    dialog.present(Some(&banner));
                },
            );
        });
    }
}

/// The banner line for `count` leftover workouts.
fn leftover_title(count: i64) -> String {
    match count {
        1 => "1 workout from an ended program is still on your calendar".to_string(),
        n => format!("{n} workouts from ended programs are still on your calendar"),
    }
}

fn leftover_heading(count: i64) -> String {
    match count {
        1 => "Remove 1 Workout?".to_string(),
        n => format!("Remove {n} Workouts?"),
    }
}

/// The toast after a cleanup. Zero is possible: everything may have been ridden
/// or removed between the dialog opening and the button being pressed.
fn removed_message(removed: u64) -> String {
    match removed {
        0 => "Nothing left to remove".to_string(),
        1 => "Removed 1 workout".to_string(),
        n => format!("Removed {n} workouts"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_word_the_leftover_banner_for_one_and_for_many() {
        assert_eq!(
            leftover_title(1),
            "1 workout from an ended program is still on your calendar"
        );
        assert_eq!(
            leftover_title(14),
            "14 workouts from ended programs are still on your calendar"
        );
        assert_eq!(leftover_heading(1), "Remove 1 Workout?");
        assert_eq!(removed_message(0), "Nothing left to remove");
        assert_eq!(removed_message(1), "Removed 1 workout");
        assert_eq!(removed_message(3), "Removed 3 workouts");
    }
}
