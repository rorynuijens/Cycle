//! Following workouts on the calendar that belong to no plan.

use adw::prelude::*;
use chrono::NaiveDate;
use std::rc::Rc;

use super::PlanCard;
use crate::data::db;
use crate::training::analytics::week_start_of;
use crate::training::program::Cycle;

impl PlanCard {
    /// The offer made when the calendar holds a plan the app is not tracking.
    pub(super) fn render_orphans(&self, orphans: Option<(NaiveDate, NaiveDate, i64)>) {
        let Some((first, last, count)) = orphans else {
            self.adopt.root.set_visible(false);
            return;
        };
        let (title, text) = orphans_offer(first, last, count);
        self.adopt.show(&title, &text);
    }

    pub(super) fn connect_adopt(self: &Rc<Self>) {
        let pool = self.pool.clone();
        let rt_handle = self.rt_handle.clone();
        let on_toast = Rc::clone(&self.on_toast);
        // Weak: the card holds this button (CLAUDE.md §2.4).
        let card = Rc::downgrade(self);
        self.adopt.button.connect_clicked(move |_| {
            let Some(card) = card.upgrade() else { return };
            let pool_read = pool.clone();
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
                    let start = week_start_of(first);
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
                                    .title(match adopted {
                                        1 => "Following 1 workout as a plan".to_string(),
                                        n => format!("Following {n} workouts as a plan"),
                                    })
                                    .timeout(5)
                                    .build(),
                            );
                            card.reload();
                        }
                        Err(e) => {
                            tracing::error!("adopting scheduled workouts: {e}");
                            on_toast(
                                adw::Toast::builder()
                                    .title("Could not follow your scheduled workouts")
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

fn orphans_offer(first: NaiveDate, last: NaiveDate, count: i64) -> (String, String) {
    if count == 1 {
        return (
            "1 workout on your calendar is in no plan".to_string(),
            format!(
                "It is on {}. Follow it as a plan, and this page can suggest changes.",
                first.format("%-d %B")
            ),
        );
    }
    (
        format!("{count} workouts on your calendar are in no plan"),
        format!(
            "They run from {} to {}. Follow them as a plan, and this page shows your weeks and \
             suggests changes.",
            first.format("%-d %B"),
            last.format("%-d %B")
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::super::testing::date;
    use super::*;

    #[test]
    fn should_offer_to_follow_one_workout_or_many() {
        let (first, last) = (date(2027, 1, 4), date(2027, 2, 12));
        let (title, text) = orphans_offer(first, last, 12);
        assert_eq!(title, "12 workouts on your calendar are in no plan");
        assert!(text.starts_with("They run from 4 January to 12 February."));
        let (title, text) = orphans_offer(first, first, 1);
        assert_eq!(title, "1 workout on your calendar is in no plan");
        assert!(text.starts_with("It is on 4 January."));
    }
}
