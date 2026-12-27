use super::*;

const FACE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 144 144"><rect x="22" y="2" width="100" height="140" rx="16" fill="white"/></svg>"#;
const INSET: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 144 144"><rect x="23" y="3" width="98" height="138" rx="15" fill="white"/></svg>"#;

#[derive(Default)]
pub(super) struct Fan {
    from: f32,
    expanded: bool,
    start: Option<Instant>,
}
impl Fan {
    fn sample(&self) -> (f32, bool) {
        let t = self
            .start
            .map_or(1., |start| (start.elapsed().as_secs_f32() / 0.24).min(1.));
        let target = if self.expanded { 1. } else { 0. };
        (target + (self.from - target) * (1. - t).powi(2), t < 1.)
    }
}

impl Board {
    pub(super) fn fan_hover(
        &self,
        cx: &Context<Self>,
    ) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let board = cx.entity().downgrade();
        move |over, _, cx| {
            let _ = board.update(cx, |b, cx| {
                let fan = &mut b.ui.fan;
                if b.motion && !cx.reduce_motion() && b.panel.is_empty() && fan.expanded != *over {
                    fan.from = fan.sample().0;
                    fan.expanded = *over;
                    fan.start = Some(Instant::now());
                    cx.notify();
                }
            });
        }
    }

    pub(super) fn waiting_hand(&self, h: f32, w: &mut Window) -> Div {
        let c = self.board_colors();
        let (phase, animating) = self.ui.fan.sample();
        if animating {
            w.request_animation_frame();
        }
        let width = (f32::from(w.viewport_size().width) * 0.09)
            .clamp(74., 110.)
            .min(h * 0.48);
        let mut hand = div()
            .relative()
            .w(px(width * 3.8))
            .h(px(width * 1.85))
            .flex_none();
        for i in 0..5 {
            let slot = i as f32 - 2.;
            let angle = (slot * (13. + phase)).to_radians();
            let (sin, cos) = angle.sin_cos();
            // LaneFan rotates each layer around the same pivot, 105% down a 1:1.4 card.
            let layer = |data: &'static [u8], dx: f32, y: f32, size: f32, tint: u32| {
                let dy = y - 1.47;
                let x = width * (1.9 + slot * (0.38 + phase * 0.04) + dx * cos - dy * sin);
                let y = width * (1.54 + dx * sin + dy * cos);
                svg()
                    .data(data)
                    .absolute()
                    .left(px(x - size / 2.))
                    .top(px(y - size / 2.))
                    .size(px(size))
                    .text_color(rgb(tint))
                    .with_transformation(Transformation::rotate(radians(angle)))
            };
            let (edge, face, ink) = if i == 4 {
                (c.gold, c.soft, c.gold)
            } else {
                (c.line, if self.dark { 0x242528 } else { 0xffffff }, c.ink)
            };
            hand = hand
                .child(layer(FACE, 0., 0.7, width * 1.44, edge))
                .child(layer(INSET, 0., 0.7, width * 1.44, face))
                .child(layer(lane_glyph(i), -0.245, 0.255, width * 0.31, ink));
            if i == 4 {
                hand = hand.child(layer(art::icon("die"), 0.245, 1.145, width * 0.31, ink));
            }
        }
        hand
    }
}
