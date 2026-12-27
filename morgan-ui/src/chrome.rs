use super::*;
pub const BUTTONS_WIDTH: f32 = 138.;
const MIN: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" viewBox="0 0 14 14"><path stroke="white" d="M2 7.5h10"/></svg>"#;
const MAX: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" viewBox="0 0 14 14"><rect x="2.5" y="2.5" width="9" height="9" rx="1" stroke="white" fill="none"/></svg>"#;
const RESTORE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" viewBox="0 0 14 14"><path stroke="white" fill="none" d="M4.5 4.5v-2h7v7h-2m-7-5h7v7h-7z"/></svg>"#;
const CLOSE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" viewBox="0 0 14 14"><path stroke="white" d="M2 2l10 10M2 12L12 2"/></svg>"#;
pub fn caption_buttons(c: ThemeColors, w: &Window) -> Div {
    let mut bar = row()
        .absolute()
        .top_0()
        .right_0()
        .h(px(HEADER_HEIGHT))
        .child(div().w(px(1.)).h(px(18.)).bg(rgb(c.line)));
    // Native hit testing handles Snap Layouts and routes Close through the tray preference.
    for (id, area, glyph) in [
        ("minimize", WindowControlArea::Min, MIN),
        (
            "maximize",
            WindowControlArea::Max,
            if w.is_maximized() { RESTORE } else { MAX },
        ),
        ("close-window", WindowControlArea::Close, CLOSE),
    ] {
        bar = bar.child(
            row()
                .id(id)
                .group(id)
                .w(px(BUTTONS_WIDTH / 3.))
                .h_full()
                .justify_center()
                .window_control_area(area)
                .hover(move |s| {
                    if id == "close-window" {
                        s.bg(rgb(0xc42b1c))
                    } else {
                        s.bg(rgb(c.hover))
                    }
                })
                .child(
                    svg()
                        .data(glyph)
                        .size(px(14.))
                        .text_color(rgb(c.muted))
                        .group_hover(id, move |s| {
                            s.text_color(rgb(if id == "close-window" {
                                0xffffff
                            } else {
                                c.ink
                            }))
                        }),
                ),
        );
    }
    bar
}
