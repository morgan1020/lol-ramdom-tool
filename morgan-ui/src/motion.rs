//! Keep hit boxes and text fixed. Each visual has its own one-shot timeline.
use super::*;
use crate::helix;
use std::{
    collections::HashMap,
    f32::consts::{PI, TAU},
};

#[derive(Default)]
pub struct Icons(HashMap<String, (Instant, f32)>);
pub fn duration(icon: &str) -> f32 {
    match icon {
        "settings" => 0.86,
        "sync" => 0.72,
        "stats" => 0.56,
        "shuffle" => 0.82,
        "users" => 0.30,
        _ => 0.44,
    }
}
impl Icons {
    pub fn play(&mut self, key: &str, seconds: f32) -> bool {
        if seconds <= 0. || !seconds.is_finite() || self.progress(key) < 1. {
            return false;
        }
        self.0.insert(key.to_owned(), (Instant::now(), seconds));
        true
    }
    pub fn start(&mut self, key: &str, icon: &str) -> bool {
        icon != "discord" && self.play(key, duration(icon))
    }
    pub fn active_count(&self) -> usize {
        self.0.len()
    }
    pub fn progress(&self, key: &str) -> f32 {
        self.0
            .get(key)
            .map_or(1., |(at, d)| (at.elapsed().as_secs_f32() / d).min(1.))
    }
    pub fn tick(&mut self, enabled: bool) -> bool {
        self.0
            .retain(|_, (at, d)| enabled && at.elapsed().as_secs_f32() < *d);
        !self.0.is_empty()
    }
}
fn smooth(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}
fn turn(t: f32) -> f32 {
    TAU * smooth(t)
}
fn arc(t: f32) -> f32 {
    (PI * t).sin().powi(2)
}
fn phase(t: f32, start: f32, width: f32) -> f32 {
    ((t - start) / width).clamp(0., 1.)
}

impl Icons {
    pub fn icon(&self, key: &str, icon: &str, n: f32, color: u32) -> Div {
        self.glyph(key, icon, art::icon(icon), n, color)
    }
    pub fn glyph(&self, key: &str, icon: &str, glyph: &'static [u8], n: f32, color: u32) -> Div {
        let t = self.progress(key);
        let a = arc(t);
        let slot = row().relative().justify_center().size(px(n)).flex_none();
        let layer = |data: &'static [u8]| {
            svg()
                .data(data)
                .size(px(n))
                .text_color(rgb(color))
                .flex_none()
        };
        let symbol = || layer(glyph);
        let shift = |x: f32, y: f32| Transformation::translate(point(px(x * n), px(y * n)));
        let rotate = |angle| symbol().with_transformation(Transformation::rotate(radians(angle)));
        match icon {
            "settings" | "refresh" => slot.child(rotate(turn(t))),
            "stats" => {
                let mut bars = slot.items_end().gap(px(n * 0.12));
                for (i, h) in [0.52, 0.92, 0.68].into_iter().enumerate() {
                    let v = arc(phase(t, i as f32 * 0.14, 0.72));
                    bars = bars.child(
                        div()
                            .rounded_full()
                            .bg(rgb(color))
                            .w(px(n * 0.17))
                            .h(px(n * (h + v * [0.33, -0.42, 0.27][i]))),
                    );
                }
                bars
            }
            "copy" => slot
                .child(
                    layer(art::icon("copy-back"))
                        .absolute()
                        .left_0()
                        .top_0()
                        .with_transformation(shift(-0.08 * a, -0.08 * a).with_alpha(1. - 0.4 * a)),
                )
                .child(
                    layer(art::icon("copy-front")).with_transformation(shift(0.09 * a, 0.09 * a)),
                ),
            "users" => slot.child(layer(art::members(a))),
            "pool" => {
                let mut grid = slot;
                for (i, (x, y)) in [(3., 3.), (14., 3.), (14., 14.), (3., 14.)]
                    .into_iter()
                    .enumerate()
                {
                    let v = arc(phase(t, i as f32 * 0.17, 0.49));
                    grid = grid.child(
                        div()
                            .absolute()
                            .left(px(n * x / 24.))
                            .top(px(n * y / 24.))
                            .size(px(n * 7. / 24.))
                            .border_1()
                            .border_color(rgb(color))
                            .bg(rgb(color).opacity(v * 0.75)),
                    );
                }
                grid
            }
            "sun" => slot.child(rotate(smooth(t) * PI / 4.)),
            "moon" => slot.child(rotate(-0.24 * a)),
            // Move the SVG's layout box, leaving the texture sampling transform untouched.
            "send" => slot.child(
                symbol()
                    .absolute()
                    .left(px(0.13 * n * a))
                    .top(px(-0.13 * n * a)),
            ),
            "chevron" => slot.child(symbol().with_transformation(shift(0., 0.14 * a))),
            "plus" => slot.child(rotate(smooth(t) * PI / 2.)),
            "shuffle" => slot.child(layer(helix::frame(t))),
            "shield" => slot.child(layer(art::verification(phase(t, 0.16, 0.74)))),
            "die" if t < 1. => slot.child(rotate(0.26 * (TAU * t).sin() * (1. - t))),
            "seat-role" if t < 1. => {
                slot.child(symbol().with_transformation(shift(0., -0.095 * a)))
            }
            "seat-secondary" if t < 1. => {
                slot.child(symbol().with_transformation(shift(0., -0.12 * arc(phase(t, 0.2, 0.8)))))
            }
            "role" if t < 1. => {
                let span = n * 0.42;
                let x = (n + span) * smooth(t) - span;
                slot.child(symbol().opacity(1. - 0.30 * a)).child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top_0()
                        .w(px(span))
                        .h(px(n))
                        .overflow_hidden()
                        .child(symbol().relative().left(px(-x)))
                        .opacity(a),
                )
            }
            // Confirmation marks, locks and other status glyphs stay still.
            _ => slot.child(symbol()),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn member_and_verification_frames() {
        let svg = |bytes: &'static [u8]| std::str::from_utf8(bytes).unwrap();
        assert_eq!(art::icon("users"), art::members(0.));
        assert_ne!(art::members(0.), art::members(1.));
        for i in 0..=36 {
            let t = i as f32 / 36.;
            let people = svg(art::members(t));
            assert_eq!(people.matches("<circle").count(), 2);
            assert!(!people.contains("opacity"));
            let shield = svg(art::verification(t));
            assert!(shield.contains("m12 3 8 3v6"));
            assert_eq!(shield.matches("<path").count(), if i == 0 { 1 } else { 2 });
            assert!(!shield.contains("opacity"));
        }
        assert_eq!(art::verification(1.), art::icon("shield"));
    }
    #[::core::prelude::v1::test]
    fn gear_travels_one_full_turn_without_reversing() {
        assert_eq!(turn(0.), 0.);
        assert_eq!(turn(0.5), PI);
        assert_eq!(turn(1.), TAU);
        for i in 0..100 {
            assert!(turn((i + 1) as f32 / 100.) > turn(i as f32 / 100.));
        }
    }
    #[::core::prelude::v1::test]
    fn hover_click_and_reduced_motion() {
        let mut icons = Icons::default();
        assert!(!icons.start("discord", "discord"));
        assert!(icons.start("gear", "settings"));
        assert!(!icons.start("gear", "settings"));
        assert!(icons.start("arrow", "shuffle"));
        assert_eq!(icons.active_count(), 2);
        assert!(!icons.tick(false));
        assert_eq!(icons.progress("gear"), 1.);
    }
}
