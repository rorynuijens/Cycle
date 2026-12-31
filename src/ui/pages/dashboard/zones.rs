//! Where the time went: power zones, and heart rate zones under them.

use adw::prelude::*;

use super::section;
use crate::data::athlete::ZONE_COLORS;
use crate::ui::widgets::zone_bar::ZoneBar;

const POWER: [&str; 7] = [
    "Z1 Recovery",
    "Z2 Endurance",
    "Z3 Tempo",
    "Z4 Threshold",
    "Z5 VO₂ max",
    "Z6 Anaerobic",
    "Z7 Sprint",
];
const HEART_RATE: [&str; 5] = [
    "Z1 Easy",
    "Z2 Aerobic",
    "Z3 Tempo",
    "Z4 Threshold",
    "Z5 Max",
];

/// Time in a zone, at the precision that still means something at its size.
fn duration(secs: u32) -> String {
    match secs {
        0 => "0".into(),
        1..=59 => "<1 min".into(),
        60..=3599 => format!("{} min", secs / 60),
        3600..=35_999 => format!("{}.{} h", secs / 3600, secs % 3600 / 360),
        _ => format!("{} h", secs / 3600),
    }
}

/// One bar with a legend that gives each zone's time.
struct Zones {
    root: gtk::Box,
    title: &'static str,
    names: &'static [&'static str],
    bar: ZoneBar,
    times: Vec<gtk::Label>,
}

impl Zones {
    fn new(title: &'static str, names: &'static [&'static str]) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .visible(false)
            .build();
        root.append(
            &gtk::Label::builder()
                .label(title)
                .xalign(0.0)
                .css_classes(["caption-heading", "dim-label"])
                .build(),
        );
        let bar = ZoneBar::new(title);
        bar.widget().set_content_height(24);
        root.append(bar.widget());

        let legend = gtk::Grid::builder()
            .column_spacing(18)
            .row_spacing(6)
            .column_homogeneous(true)
            .build();
        let times = names
            .iter()
            .enumerate()
            .map(|(zone, name)| {
                let (entry, time) = entry(zone, name);
                legend.attach(&entry, zone as i32 % 2, zone as i32 / 2, 1, 1);
                time
            })
            .collect();
        root.append(&legend);
        Self {
            root,
            title,
            names,
            bar,
            times,
        }
    }

    /// Show the time per zone, or hide when there is none. Returns whether there was any.
    fn set(&self, seconds: &[u32]) -> bool {
        let any = seconds.iter().any(|&s| s > 0);
        self.root.set_visible(any);
        self.bar.set_seconds(seconds);
        for (label, &secs) in self.times.iter().zip(seconds) {
            label.set_label(&duration(secs));
        }
        self.bar
            .widget()
            .update_property(&[gtk::accessible::Property::Label(&describe(
                self.title, self.names, seconds,
            ))]);
        any
    }
}

fn describe(title: &str, names: &[&str], seconds: &[u32]) -> String {
    let list: Vec<String> = names
        .iter()
        .zip(seconds)
        .map(|(name, &secs)| format!("{name} {}", duration(secs)))
        .collect();
    format!("{title}, time in zones: {}.", list.join(", "))
}

/// A swatch, a zone's name and the label for its time.
fn entry(zone: usize, name: &str) -> (gtk::Box, gtk::Label) {
    let swatch = gtk::DrawingArea::builder()
        .content_width(12)
        .content_height(12)
        .valign(gtk::Align::Center)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let (r, g, b) = ZONE_COLORS[zone];
    swatch.set_draw_func(move |_, cr, w, h| {
        // As strong as in the bar itself.
        cr.set_source_rgba(r, g, b, 0.85);
        cr.rectangle(0.0, 0.0, f64::from(w), f64::from(h));
        cr.fill().ok();
    });
    let time = gtk::Label::builder()
        .xalign(1.0)
        .css_classes(["caption", "numeric"])
        .build();
    let entry = gtk::Box::builder().spacing(6).build();
    entry.append(&swatch);
    entry.append(
        &gtk::Label::builder()
            .label(name)
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["caption"])
            .build(),
    );
    entry.append(&time);
    (entry, time)
}

pub struct ZonesSection {
    root: gtk::Box,
    power: Zones,
    heart_rate: Zones,
    empty: gtk::Label,
}

impl ZonesSection {
    pub fn new() -> Self {
        let (root, caption) = section("Time in Zones");
        caption.set_label("All rides");
        let power = Zones::new("Power", &POWER);
        let heart_rate = Zones::new("Heart rate", &HEART_RATE);
        let empty = gtk::Label::builder()
            .label("Adding up your rides…")
            .vexpand(true)
            .css_classes(["dim-label"])
            .build();
        let content = super::card_content(18);
        content.append(&power.root);
        content.append(&heart_rate.root);
        content.append(&empty);
        root.append(&super::card(&content));
        Self {
            root,
            power,
            heart_rate,
            empty,
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    pub fn set(&self, power: &[u32; 7], heart_rate: &[u32; 5]) {
        let any = self.power.set(power) | self.heart_rate.set(heart_rate);
        self.empty.set_label("No ride with power or heart rate yet");
        self.empty.set_visible(!any);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_write_a_time_at_the_precision_it_deserves() {
        for (secs, text) in [
            (0, "0"),
            (1, "<1 min"),
            (59, "<1 min"),
            (60, "1 min"),
            (3599, "59 min"),
            (3600, "1.0 h"),
            (35_999, "9.9 h"),
            (36_000, "10 h"),
            (1_123_200, "312 h"),
        ] {
            assert_eq!(duration(secs), text);
        }
    }

    #[test]
    fn should_have_a_colour_for_every_zone() {
        assert_eq!(POWER.len(), ZONE_COLORS.len());
        assert_eq!(
            describe("Heart rate", &HEART_RATE[..2], &[600, 0]),
            "Heart rate, time in zones: Z1 Easy 10 min, Z2 Aerobic 0."
        );
    }
}
