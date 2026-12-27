//! Morgan UI — shared Windows desktop components.
use gpui_kit::{prelude::*, *};
use std::time::{Duration, Instant};
pub mod art;
mod chrome;
mod helix;
pub mod motion;
pub use chrome::{caption_buttons, BUTTONS_WIDTH};
pub const FONT: &str = "Microsoft JhengHei UI";
pub const SUCCESS: u32 = 0x288561;
pub const HEADER_HEIGHT: f32 = 48.;
pub const CONTROL_HEIGHT: f32 = 40.;
pub const BODY_SIZE: f32 = 14.;
pub const RADIUS: f32 = 10.;
pub const GAP: f32 = 12.;

pub fn row() -> Div {
    div().flex().flex_row().items_center()
}
pub fn col() -> Div {
    div().flex().flex_col()
}
pub fn txt(s: impl Into<SharedString>, n: f32, c: u32) -> Div {
    div()
        .text_size(px(n))
        .line_height(px(n * 1.5))
        .text_color(rgb(c))
        .child(s.into())
}
pub fn ico(k: &str, n: f32, c: u32) -> Svg {
    svg().data(art::icon(k)).size(px(n)).text_color(rgb(c))
}
#[derive(Clone, Copy)]
pub struct ThemeColors {
    pub dark: bool,
    pub bg: u32,
    pub paper: u32,
    pub ink: u32,
    pub muted: u32,
    pub line: u32,
    pub soft: u32,
    pub gold: u32,
    pub hover: u32,
}
impl ThemeColors {
    pub fn new(dark: bool) -> ThemeColors {
        if dark {
            ThemeColors {
                dark,
                bg: 0x0c0d0e,
                paper: 0x191a1c,
                ink: 0xf6f6f7,
                muted: 0xbfc0c7,
                line: 0x393a3f,
                soft: 0x392d19,
                gold: 0xffd573,
                hover: 0x28292c,
            }
        } else {
            ThemeColors {
                dark,
                bg: 0xeef1f5,
                paper: 0xffffff,
                ink: 0x191a1c,
                muted: 0x485363,
                line: 0xcbd2dc,
                soft: 0xffedbb,
                gold: 0x805400,
                hover: 0xdfe5ed,
            }
        }
    }
    pub fn pill(self, id: impl Into<SharedString>) -> Stateful<Div> {
        let hover = self.hover;
        row()
            .id(id.into())
            .justify_center()
            .gap(px(7.))
            .h(px(CONTROL_HEIGHT))
            .px(px(13.))
            .rounded_full()
            .cursor_pointer()
            .hover(move |s| s.bg(rgb(hover)))
    }
    pub fn sync_theme(&self, cx: &mut App) {
        use gpui_kit::component::{Theme, ThemeMode};
        Theme::change(
            if self.dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            None,
            cx,
        );
    }
    pub fn label(&self, text: impl Into<String>) -> Div {
        div()
            .text_size(px(BODY_SIZE))
            .text_color(rgb(if self.dark { 0xd6d9df } else { 0x353943 }))
            .child(text.into())
    }
    pub fn button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<String>,
        kind: Button,
    ) -> Stateful<Div> {
        let c = *self;
        let primary = kind == Button::Primary;
        let danger = kind == Button::Danger;
        let subtle = matches!(kind, Button::Danger | Button::Quiet);
        let ink = if danger {
            if self.dark {
                0xff9994
            } else {
                0xaf3932
            }
        } else if primary {
            c.paper
        } else {
            c.ink
        };
        let base = if primary {
            c.ink
        } else if subtle {
            c.paper
        } else {
            c.bg
        };
        let hover = if primary { c.muted } else { c.hover };

        self.label(label)
            .id(id.into())
            .text_color(rgb(ink))
            .px(px(12.))
            .py(px(7.))
            .rounded(px(RADIUS))
            .bg(rgb(base))
            .cursor_pointer()
            .hover(move |s| s.bg(rgb(hover)))
            .active(|s| s.opacity(0.72))
    }
    pub fn enter(enabled: bool, surface: Div, key: &str) -> AnyElement {
        if !enabled {
            return surface.into_any_element();
        }
        surface
            .relative()
            .with_animation(
                SharedString::from(format!("enter-{key}")),
                Animation::new(Duration::from_millis(180)).with_easing(|t| 1. - (1. - t).powi(3)),
                |el, t| el.top(px(5. * (1. - t))).opacity(0.45 + 0.55 * t),
            )
            .into_any_element()
    }
    pub fn menu_surface(&self) -> Div {
        let c = *self;
        div()
            .occlude()
            .w_full()
            .flex()
            .flex_col()
            .p(px(6.))
            .rounded(px(15.))
            .border_1()
            .border_color(rgb(c.line))
            .bg(rgb(c.paper))
            .shadow_lg()
    }
    pub fn rule(&self) -> Div {
        div().h(px(1.)).my(px(4.)).bg(rgb(self.line))
    }
    pub fn section(&self, name: &str) -> Div {
        self.label(name)
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(self.muted))
            .pt(px(4.))
    }
    pub fn sym(&self, key: &str) -> Svg {
        svg()
            .data(art::icon(key))
            .size(px(17.))
            .text_color(rgb(self.muted))
    }
    pub fn switch_row(
        &self,
        label: &'static str,
        checked: bool,
        id: &'static str,
        handler: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Div {
        use gpui_kit::component::switch::Switch;
        row()
            .justify_between()
            .min_h(px(34.))
            .child(self.label(label))
            .child(
                Switch::new(id)
                    .checked(checked)
                    .accessibility_label(label)
                    .color(rgb(SUCCESS))
                    .on_change(handler),
            )
    }
    pub fn nav(&self, id: &'static str, label: &str, icon: Div) -> Stateful<Div> {
        let c = *self;
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(GAP))
            .h(px(38.))
            .px(px(8.))
            .rounded(px(9.))
            .cursor_pointer()
            .hover(move |s| s.bg(rgb(c.bg)))
            .active(|s| s.opacity(0.7))
            .child(icon)
            .child(self.label(label).flex_1())
            .child(
                self.sym("chevron")
                    .with_transformation(Transformation::rotate(radians(
                        -std::f32::consts::FRAC_PI_2,
                    ))),
            )
    }
    pub fn dialog(&self, id: &'static str, width: f32) -> Stateful<Div> {
        col()
            .id(id)
            .occlude()
            .bg(rgb(self.paper))
            .rounded(px(18.))
            .shadow_lg()
            .p(px(22.))
            .w(px(width))
            .gap(px(16.))
    }
    pub fn card(&self) -> Div {
        col()
            .rounded(px(16.))
            .p(px(20.))
            .bg(rgb(self.paper))
            .gap(px(GAP))
    }
    pub fn toast(&self, text: impl Into<SharedString>) -> Div {
        div()
            .rounded(px(RADIUS))
            .bg(rgb(0x353b46))
            .px(px(16.))
            .py(px(8.))
            .text_size(px(BODY_SIZE))
            .text_color(rgb(0xffffff))
            .child(text.into())
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Primary,
    Secondary,
    Quiet,
    Danger,
}
pub fn input(field: &gpui_kit::component::input::AnyInputState) -> Div {
    use gpui_kit::component::input::{AnyInputState, Input, Textarea};
    match field {
        AnyInputState::Input(e) => div().w_full().child(Input::new(e)),
        AnyInputState::Textarea(e) => div().w_full().child(Textarea::new(e).h(px(82.))),
        _ => unreachable!(),
    }
}

impl ThemeColors {
    pub fn workspace(&self) -> Div {
        row().rounded(px(24.)).bg(rgb(self.paper))
    }
    pub fn chart_color(&self, leading: bool) -> u32 {
        match (leading, self.dark) {
            (true, true) => 0x9fdfba,
            (true, false) => 0x397555,
            (false, true) => 0x8397b3,
            (false, false) => 0x8595ad,
        }
    }
    pub fn meter(&self, id: String, fraction: f32, color: u32, i: usize, enabled: bool) -> Div {
        let fraction = fraction.clamp(0., 1.);
        let bar = div().h_full().rounded_full().bg(rgb(color));

        let fill = if enabled {
            bar.with_animation(
                SharedString::from(id),
                Animation::new(std::time::Duration::from_millis(460)),
                move |el, t| {
                    let u = ((t - i.min(4) as f32 * 0.04) / 0.84).clamp(0., 1.);
                    el.w(relative(fraction * u * u * (3. - 2. * u)))
                },
            )
            .into_any_element()
        } else {
            bar.w(relative(fraction)).into_any_element()
        };
        div()
            .flex_1()
            .h(px(7.))
            .rounded_full()
            .bg(rgb(if self.dark { 0x333940 } else { 0xe1e5e9 }))
            .child(fill)
    }
}

#[cfg(test)]
mod tests {
    use super::{art, ThemeColors};
    #[test]
    fn text_contrast_on_surfaces() {
        fn luminance(color: u32) -> f64 {
            let channel = |shift: u32| {
                let s = ((color >> shift) & 255) as f64 / 255.;
                if s <= 0.04045 {
                    s / 12.92
                } else {
                    ((s + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        }
        for dark in [false, true] {
            let c = ThemeColors::new(dark);
            for (ink, bg) in [
                (c.ink, c.paper),
                (c.muted, c.paper),
                (c.muted, c.bg),
                (c.gold, c.soft),
            ] {
                let (a, b) = (luminance(ink), luminance(bg));
                assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5);
            }
        }
    }
    #[test]
    fn gear_teeth_are_symmetric_and_plus_has_no_marker() {
        let gear = std::str::from_utf8(art::icon("settings")).unwrap();
        let points = gear
            .split("d=\"M")
            .nth(1)
            .unwrap()
            .split('Z')
            .next()
            .unwrap()
            .split('L')
            .map(|p| {
                let (x, y) = p.split_once(' ').unwrap();
                (
                    x.parse::<f32>().unwrap() - 12.,
                    y.parse::<f32>().unwrap() - 12.,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(points.len(), 32);
        for (i, &(x, y)) in points.iter().enumerate() {
            let (u, v) = points[(i + 4) % 32];
            assert!(((x - y) * std::f32::consts::FRAC_1_SQRT_2 - u).abs() < 0.0002);
            assert!(((x + y) * std::f32::consts::FRAC_1_SQRT_2 - v).abs() < 0.0002);
        }
        let plus = std::str::from_utf8(art::icon("plus")).unwrap();
        assert!(!plus.contains("<circle"));
        assert!(plus.contains("M12 5V19M5 12H19"));
    }
}

/// A single choice from a short, fixed list. The host owns its selection.
pub type DropdownState = gpui_kit::component::select::SelectState<Vec<String>>;
pub fn dropdown_state(
    items: Vec<String>,
    selected: Option<usize>,
    w: &mut Window,
    cx: &mut App,
) -> Entity<DropdownState> {
    let index = selected
        .filter(|i| *i < items.len())
        .map(gpui_kit::component::IndexPath::new);
    cx.new(|cx| DropdownState::new(items, index, w, cx).searchable(false))
}
pub fn dropdown(state: &Entity<DropdownState>, label: &'static str) -> Div {
    div().w_full().child(
        gpui_kit::component::select::Select::new(state)
            .w_full()
            .accessibility_label(label)
            .placeholder("請選擇")
            .cleanable(false),
    )
}
