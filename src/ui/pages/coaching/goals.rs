//! What the coach works from: the rider's goals, in their own words, and the
//! answers they gave the plan builder.

use adw::prelude::*;
use sqlx::SqlitePool;
use std::cell::RefCell;
use std::rc::Rc;

use super::builder::words;
use crate::data::db;
use crate::data::training_profile::TrainingProfile;
/// Set after construction, because the page's reload closure is built from the
/// sections and so cannot exist while they are being made.
use crate::ui::ReloadHolder;

pub struct GoalsSection {
    root: gtk::Box,
    list: gtk::ListBox,
    /// The rows above the profile's, one per goal.
    goals: RefCell<Vec<adw::ActionRow>>,
    profile_row: adw::ActionRow,
    reload: ReloadHolder,
    pool: SqlitePool,
    rt_handle: tokio::runtime::Handle,
}

/// What is in the field, on one line: the list shows a goal as a row's title.
fn written(buffer: &gtk::TextBuffer) -> String {
    let (start, end) = buffer.bounds();
    let text = buffer.text(&start, &end, false);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl GoalsSection {
    /// `on_edit` opens the plan builder.
    pub fn new(
        pool: SqlitePool,
        rt_handle: tokio::runtime::Handle,
        on_edit: impl Fn() + 'static,
    ) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .build();

        let header = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .build();
        header.append(
            &gtk::Label::builder()
                .label("Goals and Training Profile")
                .halign(gtk::Align::Start)
                .hexpand(true)
                .css_classes(["heading"])
                .build(),
        );
        let add_btn = gtk::Button::builder()
            .label("Add Goal")
            .css_classes(["text-button", "flat"])
            .tooltip_text("Tell the coach what you are working towards")
            .build();
        header.append(&add_btn);
        root.append(&header);

        let list = gtk::ListBox::builder()
            .css_classes(["boxed-list"])
            .selection_mode(gtk::SelectionMode::None)
            .build();
        let edit_btn = gtk::Button::builder()
            .icon_name("document-edit-symbolic")
            .css_classes(["flat", "circular"])
            .tooltip_text("Change Your Training Profile")
            .valign(gtk::Align::Center)
            .build();
        edit_btn.connect_clicked(move |_| on_edit());
        let profile_row = adw::ActionRow::builder()
            .title("Training profile")
            .subtitle("Not filled in yet. New Plan asks the questions.")
            .activatable_widget(&edit_btn)
            .build();
        profile_row.add_suffix(&edit_btn);
        list.append(&profile_row);
        root.append(&list);

        let reload: ReloadHolder = Rc::new(RefCell::new(None));
        Self::connect_add(&add_btn, &pool, &rt_handle, &reload);

        Self {
            root,
            list,
            goals: RefCell::new(Vec::new()),
            profile_row,
            reload,
            pool,
            rt_handle,
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Hand the section the page reload, so adding or removing a goal can
    /// refresh the list it came from.
    pub fn set_reload(&self, reload: Rc<dyn Fn()>) {
        *self.reload.borrow_mut() = Some(reload);
    }

    pub fn set_profile(&self, profile: &TrainingProfile) {
        let (title, subtitle) = words::summary(profile);
        self.profile_row.set_title(&title);
        self.profile_row.set_subtitle(&subtitle);
    }

    pub fn set_goals(&self, goals: &[db::AthleteGoal]) {
        for row in self.goals.take() {
            self.list.remove(&row);
        }
        let rows: Vec<adw::ActionRow> = goals
            .iter()
            .map(|goal| {
                let row = adw::ActionRow::new();
                // The rider's own words: an & in them is not markup. Said
                // first, because the title is read the moment it is set.
                row.set_use_markup(false);
                row.set_title(&goal.description);
                row.set_subtitle("Your goal, in your own words");
                row.add_suffix(&self.delete_button(goal.id));
                row
            })
            .collect();
        for (at, row) in rows.iter().enumerate() {
            self.list.insert(row, at as i32);
        }
        *self.goals.borrow_mut() = rows;
    }

    /// The trash button on one goal's row.
    fn delete_button(&self, goal_id: i64) -> gtk::Button {
        let button = gtk::Button::builder()
            .icon_name("user-trash-symbolic")
            .css_classes(["flat", "circular"])
            .tooltip_text("Remove this goal")
            .valign(gtk::Align::Center)
            .build();

        let pool = self.pool.clone();
        let rt_handle = self.rt_handle.clone();
        let reload = Rc::clone(&self.reload);
        button.connect_clicked(move |_| {
            let pool = pool.clone();
            let reload = Rc::clone(&reload);
            crate::ui::spawn_to_main(
                &rt_handle,
                async move { db::delete_goal(&pool, goal_id).await },
                move |res| match res {
                    Ok(()) => {
                        crate::ui::call_reload(&reload);
                    }
                    Err(e) => tracing::error!("delete_goal failed: {e}"),
                },
            );
        });

        button
    }

    fn connect_add(
        button: &gtk::Button,
        pool: &SqlitePool,
        rt_handle: &tokio::runtime::Handle,
        reload: &ReloadHolder,
    ) {
        let pool = pool.clone();
        let rt_handle = rt_handle.clone();
        let reload = Rc::clone(reload);

        button.connect_clicked(move |btn| {
            let dialog = adw::AlertDialog::new(
                Some("Add Goal"),
                Some("What are you training for? For example: finish a 100 km ride by September."),
            );
            dialog.add_response("cancel", "Cancel");
            dialog.add_response("add", "Add");
            dialog.set_response_appearance("add", adw::ResponseAppearance::Suggested);
            dialog.set_default_response(Some("add"));
            dialog.set_close_response("cancel");

            // Several lines: a goal in the rider's own words is often a sentence
            // or two, and a one-line field shrinks to the width of the buttons.
            let text = gtk::TextView::builder()
                .wrap_mode(gtk::WrapMode::WordChar)
                .accepts_tab(false)
                .top_margin(12)
                .bottom_margin(12)
                .left_margin(12)
                .right_margin(12)
                .build();
            text.update_property(&[gtk::accessible::Property::Label("Your goal")]);
            let field = gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .width_request(396)
                .height_request(120)
                .overflow(gtk::Overflow::Hidden)
                .css_classes(["card"])
                .child(&text)
                .build();
            dialog.set_extra_child(Some(&field));
            dialog.set_response_enabled("add", false);
            let buffer = text.buffer();
            buffer.connect_changed(glib::clone!(
                #[weak]
                dialog,
                move |buffer| dialog.set_response_enabled("add", !written(buffer).is_empty())
            ));

            let pool = pool.clone();
            let rt_handle = rt_handle.clone();
            let reload = Rc::clone(&reload);
            dialog.connect_response(None, move |_, response| {
                if response != "add" {
                    return;
                }
                let description = written(&buffer);
                if description.is_empty() {
                    return;
                }

                let pool = pool.clone();
                let reload = Rc::clone(&reload);
                crate::ui::spawn_to_main(
                    &rt_handle,
                    async move { db::save_goal(&pool, &description).await },
                    move |res| match res {
                        Ok(_) => {
                            crate::ui::call_reload(&reload);
                        }
                        Err(e) => tracing::error!("save_goal failed: {e}"),
                    },
                );
            });

            dialog.present(Some(btn));
            text.grab_focus();
        });
    }
}
