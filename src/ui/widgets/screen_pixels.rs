//! Gives a GL view the pixels the screen has, and no more.
//!
//! GTK draws a `GtkGLArea` at a whole-number scale. On a screen at 133 % that is 200 %: 2.25
//! times the pixels the screen can show, drawn and then shrunk again. The area is made
//! smaller here by what GTK adds, and laid out enlarged by the same amount, so that one of
//! its pixels lands on one of the screen's.

use adw::prelude::*;
use gtk::subclass::prelude::*;

/// `size` in the units that make GTK's `whole` scale give the pixels of the screen's `real`
/// one. Never larger than `size`, whatever scales the desktop reports.
fn fitted(size: i32, whole: i32, real: f64) -> i32 {
    let shrink = real / f64::from(whole.max(1));
    if !shrink.is_finite() || shrink <= 0.0 || shrink >= 1.0 {
        return size;
    }
    ((f64::from(size) * shrink).round() as i32).max(1)
}

mod imp {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    pub struct ScreenPixels {
        /// The window's surface and the handler on its scale, while there is one.
        surface: RefCell<Option<(gtk::gdk::Surface, glib::SignalHandlerId)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ScreenPixels {
        const NAME: &'static str = "CycleScreenPixels";
        type Type = super::ScreenPixels;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for ScreenPixels {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for ScreenPixels {
        fn realize(&self) {
            self.parent_realize();
            let widget = self.obj();
            let Some(surface) = widget.native().and_then(|n| n.surface()) else {
                return;
            };
            // GTK lays out again by itself only when the whole-number scale changes.
            let id = surface.connect_scale_notify(glib::clone!(
                #[weak]
                widget,
                move |_| widget.queue_allocate()
            ));
            self.surface.replace(Some((surface, id)));
        }

        fn unrealize(&self) {
            if let Some((surface, id)) = self.surface.take() {
                surface.disconnect(id);
            }
            self.parent_unrealize();
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let Some(child) = self.obj().first_child() else {
                return;
            };
            let whole = self.obj().scale_factor();
            let real = self
                .surface
                .borrow()
                .as_ref()
                .map_or(f64::from(whole), |(surface, _)| surface.scale());
            let (w, h) = (fitted(width, whole, real), fitted(height, whole, real));
            let enlarge = ((w, h) != (width, height)).then(|| {
                gtk::gsk::Transform::new().scale(width as f32 / w as f32, height as f32 / h as f32)
            });
            child.allocate(w, h, -1, enlarge);
        }
    }
}

glib::wrapper! {
    /// Holds one widget, laid out at the screen's own pixels.
    pub struct ScreenPixels(ObjectSubclass<imp::ScreenPixels>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl ScreenPixels {
    pub fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let this: Self = glib::Object::builder()
            .property("hexpand", true)
            .property("vexpand", true)
            .property("overflow", gtk::Overflow::Hidden)
            .build();
        child.set_parent(&this);
        this
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_give_a_133_percent_screen_its_own_pixels() {
        // 1920×1200 units on a 2560×1600 screen, which GTK draws at 2.
        assert_eq!(fitted(1920, 2, 4.0 / 3.0) * 2, 2560);
        assert_eq!(fitted(1200, 2, 4.0 / 3.0) * 2, 1600);
    }

    #[test]
    fn should_leave_a_whole_number_scale_alone() {
        assert_eq!(fitted(1921, 1, 1.0), 1921);
        assert_eq!(fitted(1921, 2, 2.0), 1921);
    }

    #[test]
    fn should_never_enlarge_or_vanish_on_a_scale_that_makes_no_sense() {
        for real in [3.0, 0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(fitted(500, 2, real), 500, "{real}");
        }
        assert_eq!(fitted(500, 0, 1.0), 500);
        assert_eq!(fitted(1, 4, 1.1), 1);
        assert_eq!(fitted(0, 1, 1.0), 0);
    }
}
