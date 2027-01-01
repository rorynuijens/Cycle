//! Following workouts on the calendar that belong to no plan.

use adw::prelude::*;
use chrono::NaiveDate;
use std::rc::Rc;

use super::PlanCard;
use crate::data::db;
use crate::training::program::Cycle;
use crate::ui::pages::coaching::program::week_start;

impl PlanCard {
    /// The face shown when the calendar holds a plan the app is not tracking.
    pub(super) fn render_orphans(
        &self,
        orphans: Option<(NaiveDate, NaiveDate, i64)>,
        has_leftovers: bool,
    ) {
        let Some((first, last, count)) = orphans else {
            // Leftovers are the one thing worth showing with no program at
            // all: the card then holds the banner and nothing else.
            for btn in [
                &self.adopt_btn,
                &self.apply_btn,
                &self.rollover_btn,
                &self.rebuild_btn,
                &self.end_btn,
            ] {
                btn.set_visible(false);
            }
            self.group
                .set_description(Some("You are not following a program."));
            self.root.set_visible(has_leftovers);
            return;
        };

        self.group.set_description(None);
        let row = adw::ActionRow::builder()
            .title(format!(
                "{count} scheduled workouts aren't part of a program"
            ))
            .subtitle(format!(
                "They run from {} to {}. Track them and this page can tell you \
                 what you have missed and what to change.",
                first.format("%-d %B"),
                last.format("%-d %B %Y")
            ))
            .subtitle_lines(3)
            .build();
        self.add_row(row);

        self.adopt_btn.set_visible(true);
        self.apply_btn.set_visible(true);
        self.apply_btn.set_sensitive(false);
        self.rollover_btn.set_visible(false);
        self.rebuild_btn.set_visible(false);
        self.end_btn.set_visible(false);
        self.root.set_visible(true);
    }

    pub(super) fn connect_adopt(self: &Rc<Self>) {
        let pool = self.pool.clone();
        let rt_handle = self.rt_handle.clone();
        let on_toast = Rc::clone(&self.on_toast);
        let card = Rc::clone(self);
        self.adopt_btn.connect_clicked(move |_| {
            let pool_read = pool.clone();
            let card = Rc::clone(&card);
            let on_toast = Rc::clone(&on_toast);

            crate::ui::spawn_to_main(
                &rt_handle,
                async move {
                    let Some((first, last, _)) = db::orphan_entry_span(&pool_read).await? else {
                        return anyhow::Ok(0);
                    };
                    // The program starts on the Monday of the first scheduled
                    // week so its weeks line up with the calendar's, and runs
                    // long enough to cover the last session.
                    let start = week_start(first);
                    let weeks = ((last - start).num_days() / 7 + 1).max(1) as u32;
                    let id =
                        db::save_program(&pool_read, start, weeks, "", Cycle::default()).await?;
                    let adopted = db::adopt_orphan_entries(&pool_read, id).await?;
                    anyhow::Ok(adopted)
                },
                move |result| {
                    match result {
                        Ok(adopted) => {
                            on_toast(
                                adw::Toast::builder()
                                    .title(format!("Now tracking {adopted} scheduled workouts"))
                                    .timeout(5)
                                    .build(),
                            );
                            card.reload();
                        }
                        Err(e) => {
                            tracing::error!("adopting scheduled workouts: {e}");
                            on_toast(
                                adw::Toast::builder()
                                    .title("Could not track your scheduled workouts")
                                    .timeout(5)
                                    .build(),
                            );
                        }
                    };
                },
            );
        });
    }
}
