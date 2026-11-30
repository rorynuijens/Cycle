//! A small picture of the rider from behind, as the 3D camera sees them,
//! drawn flat from the same palette swatches the 3D meshes use — so a colour
//! picked in Preferences looks here as it will on the road.
//!
//! The 3D world's colours are not themed (CLAUDE.md §1.6), and neither is
//! this: it is a picture of the rider in the world, so it stands on the
//! world's road. Against the theme's own card, a black kit vanished in dark
//! mode and a white helmet in light mode.

use adw::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

use crate::data::palette::{self, Rgb};
use crate::data::rider::Avatar;

/// A box seen from behind: its left and right edges across the rider (metres,
/// right positive, as the camera sees it) and its bottom and top (metres up).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plate {
    pub left: f32,
    pub right: f32,
    pub bottom: f32,
    pub top: f32,
    pub rgb: Rgb,
}

const fn plate(left: f32, right: f32, bottom: f32, top: f32, rgb: Rgb) -> Plate {
    Plate {
        left,
        right,
        bottom,
        top,
        rgb,
    }
}

/// How far either side of the middle the picture reaches, and how high, in
/// metres: the rider's shoulders and arms, and the top of the helmet.
const HALF_WIDTH_M: f32 = 0.34;
const HEIGHT_M: f32 = 1.56;

/// The rider from behind as flat plates, farthest first, so each covers the
/// ones before it. The sizes follow `data::rider`'s boxes.
pub fn plates(a: &Avatar) -> Vec<Plate> {
    let mut p = vec![
        // The rear wheel and the seat tube above it.
        plate(-0.03, 0.03, 0.0, 0.68, a.tyre),
        plate(-0.03, 0.03, 0.34, 0.86, a.frame),
        // Arms reach forward to the bars, showing either side of the back.
        plate(-0.25, -0.15, 0.9, 1.24, a.skin),
        plate(0.15, 0.25, 0.9, 1.24, a.skin),
    ];
    for side in [-1.0f32, 1.0] {
        let z = 0.11 * side;
        // Thigh in the shorts, calf, shoe.
        p.push(plate(z - 0.06, z + 0.06, 0.52, 0.94, a.kit));
        p.push(plate(z - 0.05, z + 0.05, 0.14, 0.52, a.skin));
        p.push(plate(z - 0.06, z + 0.06, 0.08, 0.14, a.kit));
    }
    p.push(plate(-0.17, 0.17, 0.9, 1.06, a.kit));
    p.push(plate(-0.19, 0.19, 1.02, 1.3, a.jersey));
    if let Some(band) = a.band {
        p.push(plate(-0.196, 0.196, 1.2, 1.25, band));
    }
    // Head: hair under the helmet, the helmet's shell and its crown.
    p.push(plate(-0.118, 0.118, 1.27, 1.43, a.hair));
    p.push(plate(-0.14, 0.14, 1.39, 1.5, a.helmet));
    p.push(plate(-0.1, 0.1, 1.5, 1.56, a.helmet));
    if a.ponytail {
        p.push(plate(-0.045, 0.045, 1.2, 1.41, a.hair));
    }
    p
}

/// The preview, and the look it shows: set a new [`Avatar`] and redraw.
pub struct RiderPreview {
    area: gtk::DrawingArea,
    avatar: Rc<Cell<Avatar>>,
}

impl RiderPreview {
    pub fn new(avatar: Avatar) -> Self {
        let area = gtk::DrawingArea::builder()
            .content_width(132)
            .content_height(180)
            .halign(gtk::Align::Center)
            .margin_top(12)
            .margin_bottom(12)
            .build();
        area.update_property(&[gtk::accessible::Property::Label(
            "Your rider from behind, as the 3D camera sees them",
        )]);
        let avatar = Rc::new(Cell::new(avatar));
        let shown = Rc::clone(&avatar);
        area.set_draw_func(move |_, cr, width, height| {
            let (w, h) = (f64::from(width), f64::from(height));
            // The road behind the rider, corners rounded like a card's.
            let road = palette::BASE.road;
            cr.set_source_rgb(f64::from(road[0]), f64::from(road[1]), f64::from(road[2]));
            let radius = 12.0f64.min(w / 2.0).min(h / 2.0);
            cr.new_sub_path();
            cr.arc(
                w - radius,
                radius,
                radius,
                -std::f64::consts::FRAC_PI_2,
                0.0,
            );
            cr.arc(
                w - radius,
                h - radius,
                radius,
                0.0,
                std::f64::consts::FRAC_PI_2,
            );
            cr.arc(
                radius,
                h - radius,
                radius,
                std::f64::consts::FRAC_PI_2,
                std::f64::consts::PI,
            );
            cr.arc(
                radius,
                radius,
                radius,
                std::f64::consts::PI,
                1.5 * std::f64::consts::PI,
            );
            cr.close_path();
            if let Err(e) = cr.fill() {
                tracing::warn!("Could not draw the rider preview: {e}");
                return;
            }
            // The rider inside a margin of road, one scale for both axes so
            // they keep their shape, centred both ways.
            let pad = 12.0;
            let (inner_w, inner_h) = ((w - 2.0 * pad).max(1.0), (h - 2.0 * pad).max(1.0));
            let scale =
                (inner_w / f64::from(2.0 * HALF_WIDTH_M)).min(inner_h / f64::from(HEIGHT_M));
            let mid = w / 2.0;
            let foot = h - (h - f64::from(HEIGHT_M) * scale) / 2.0;
            for p in plates(&shown.get()) {
                cr.set_source_rgb(
                    f64::from(p.rgb[0]),
                    f64::from(p.rgb[1]),
                    f64::from(p.rgb[2]),
                );
                let x = mid + f64::from(p.left) * scale;
                let y = foot - f64::from(p.top) * scale;
                cr.rectangle(
                    x,
                    y,
                    f64::from(p.right - p.left) * scale,
                    f64::from(p.top - p.bottom) * scale,
                );
                if let Err(e) = cr.fill() {
                    tracing::warn!("Could not draw the rider preview: {e}");
                    return;
                }
            }
        });
        Self { area, avatar }
    }

    pub fn widget(&self) -> &gtk::DrawingArea {
        &self.area
    }

    /// Show `avatar` instead.
    pub fn set_avatar(&self, avatar: Avatar) {
        self.avatar.set(avatar);
        self.area.queue_draw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::rider::{Part, RiderLook};

    #[test]
    fn should_keep_every_plate_inside_the_picture() {
        let look = RiderLook::default()
            .with(Part::Band, 1)
            .with(Part::HairStyle, 1);
        for p in plates(&look.avatar()) {
            assert!(p.left < p.right && p.bottom < p.top, "{p:?}");
            assert!(p.left >= -HALF_WIDTH_M && p.right <= HALF_WIDTH_M, "{p:?}");
            assert!(p.bottom >= 0.0 && p.top <= HEIGHT_M, "{p:?}");
        }
    }

    #[test]
    fn should_draw_the_band_and_ponytail_over_what_they_cover() {
        let look = RiderLook::default()
            .with(Part::Band, 9)
            .with(Part::HairStyle, 1);
        let a = look.avatar();
        let drawn = plates(&a);
        let jersey = drawn.iter().position(|p| p.rgb == a.jersey).unwrap();
        let band = drawn.iter().position(|p| Some(p.rgb) == a.band).unwrap();
        assert!(band > jersey);
        // The ponytail is the last thing drawn: it hangs nearest the camera.
        assert_eq!(drawn.last().map(|p| p.rgb), Some(a.hair));
        assert_eq!(drawn.last().map(|p| p.left), Some(-0.045));
    }

    #[test]
    fn should_draw_no_band_or_ponytail_for_todays_rider() {
        let a = Avatar::default();
        assert_eq!(plates(&a).len(), 15);
        assert!(!plates(&a).iter().any(|p| p.left == -0.045));
    }
}
