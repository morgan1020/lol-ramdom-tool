//! The roster source and the number of online peers are independent.
use super::*;

impl Board {
    pub(super) fn source_line(&self, count: usize, cx: &mut Context<Self>) -> Div {
        let c = self.board_colors();
        let room = self.room_active();
        if room && self.room["room"]["pendingApproval"] == true && !self.sync_interrupted() {
            return row().h(px(25.)).child(txt("LoL 大廳", 14., c.muted));
        }
        let source = if room && self.room["groupMode"] != true {
            "手動房間"
        } else if self.using_lobby() || room {
            "LoL 大廳"
        } else if count == 0 && self.following() && self.bg["offline"] != true {
            "等待 LoL 大廳"
        } else {
            "手動名單"
        };
        let summary = if count == 0 {
            source.to_string()
        } else {
            format!("{source}  ·  {count}/5 人")
        };
        let mut trigger = row()
            .gap(px(7.))
            .h(px(25.))
            .child(txt(summary, 14., c.muted));
        if let Some((note, live)) = self.source_notice() {
            let color = if live {
                if self.dark {
                    0x8adbb4
                } else {
                    0x1d7351
                }
            } else {
                c.gold
            };
            trigger = trigger
                .child(div().ml(px(5.)).rounded_full().size(px(7.)).bg(rgb(color)))
                .child(txt(note, 14., color));
        }
        if self.following() && !room && self.bg["offline"] != true {
            trigger = trigger.child(
                row()
                    .id("refresh-roster")
                    .size(px(26.))
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .hover(move |el| el.bg(rgb(c.hover)))
                    .on_hover(self.preview_hover("lobby:refresh", cx))
                    .child(self.action_icon("lobby:refresh", "refresh", 15., c.muted))
                    .on_click(cx.listener(|b, _, w, cx| b.act("lobby:refresh", w, cx))),
            );
        }
        if !room && self.following() && self.prefs["groupSync"] == true && count > 1 {
            if let Some(ready) = self.bg["reapplyReady"].as_bool() {
                trigger = trigger.child(if ready && !self.room_busy() {
                    row().child(self.btn("重新申請同步", "rooms:reapply", cx))
                } else {
                    row().child(txt(
                        if ready {
                            "申請中…"
                        } else {
                            "稍後可重新申請同步"
                        },
                        13.,
                        c.muted,
                    ))
                });
            }
        }
        trigger
    }
}
