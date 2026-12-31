//! What the coach wrote, laid out in sections.

use adw::prelude::*;

use crate::ai::context::parse_ai_sections;
use crate::ui::markdown::to_pango;

/// A block of AI output: structured sections when the model returns them,
/// a single formatted paragraph otherwise.
#[derive(Clone)]
pub(in crate::ui::pages) struct AiOutput {
    pub container: gtk::Box,
    fallback: gtk::Label,
}

impl AiOutput {
    /// Build the output area. `placeholder` is what stands in before the first
    /// request, so the card explains itself rather than sitting blank.
    pub fn new(placeholder: &str, margin_y: i32) -> Self {
        let container = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(0)
            .build();
        let fallback = gtk::Label::builder()
            .label(placeholder)
            .css_classes(["dim-label"])
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .wrap(true)
            .selectable(true)
            .xalign(0.0)
            .margin_top(margin_y)
            .margin_bottom(margin_y)
            .margin_start(12)
            .margin_end(12)
            .build();
        container.append(&fallback);
        Self {
            container,
            fallback,
        }
    }

    /// Replace the output with `text`, splitting it into sections when the
    /// model returned numbered headings.
    pub fn set_text(&self, text: &str) {
        // Drop everything after the fallback label, which is always child 0.
        while let Some(child) = self.container.last_child() {
            if child == *self.fallback.upcast_ref::<gtk::Widget>() {
                break;
            }
            self.container.remove(&child);
        }

        let sections = parse_ai_sections(text);
        if sections.is_empty() {
            self.fallback.set_markup(&to_pango(text));
            self.fallback.remove_css_class("dim-label");
            self.fallback.set_visible(true);
            return;
        }

        self.fallback.set_visible(false);
        for (heading, body) in sections {
            self.container
                .append(&gtk::Separator::new(gtk::Orientation::Horizontal));

            let section = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(6)
                .margin_top(12)
                .margin_bottom(12)
                .margin_start(12)
                .margin_end(12)
                .build();

            let heading_label = gtk::Label::builder()
                .halign(gtk::Align::Start)
                .css_classes(["caption-heading"])
                .build();
            heading_label.set_markup(&to_pango(&heading));
            section.append(&heading_label);

            let body_label = gtk::Label::builder()
                .halign(gtk::Align::Start)
                .wrap(true)
                .selectable(true)
                .xalign(0.0)
                .build();
            body_label.set_markup(&to_pango(&body));
            section.append(&body_label);

            self.container.append(&section);
        }
    }

    /// Show a plain status line — progress, or why a request produced nothing.
    pub fn set_status(&self, text: &str) {
        self.fallback.set_text(text);
        self.fallback.remove_css_class("dim-label");
    }
}
