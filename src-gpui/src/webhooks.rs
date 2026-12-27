//! The desktop worker owns the queue and all stored URLs. Both solo and shared
//! draws enter that same queue. Rendering or restoring a window never enqueues.
use crate::*;
use gpui_kit::{prelude::*, *};

const NAME: &str = "discord:name";
const URL: &str = "discord:secret";

#[derive(Default)]
pub(crate) struct Discord {
    pending: bool,
    adding: bool,
    highlight: Option<usize>,
    scroll: ScrollHandle,
    editing: Option<String>,
    removing: Option<String>,
    error: String,
}

fn destinations(settings: &Value) -> &[Value] {
    settings["destinations"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}

pub(crate) fn active(settings: &Value) -> Option<&str> {
    if settings["enabled"] != true {
        return None;
    }
    let id = settings["activeDestinationId"].as_str()?;
    destinations(settings).iter().find(|d| d["id"] == id)?["label"].as_str()
}

fn current_round<'a>(room: &'a Value, solo: &'a Value) -> Option<&'a str> {
    if room["room"].is_object() && room["room"]["closed"] != true {
        let result = &room["room"]["result"];
        if result["archived"] == true {
            return None;
        }
        return result["id"].as_str();
    }
    solo["result"].as_array().filter(|a| !a.is_empty())?;
    solo["round"].as_str()
}

fn editor_payload(name: &str, url: &str, previous: Option<&str>) -> Result<Value, &'static str> {
    let name = name.trim();
    let url = url.trim();
    if name.is_empty() || name.encode_utf16().count() > 80 {
        return Err("自訂名稱需為 1～80 個字元。");
    }
    if name.to_ascii_lowercase().contains("/webhooks/") {
        return Err("請將 Webhook 網址貼到下方的網址欄。");
    }
    if previous.is_none() && url.is_empty() {
        return Err("請貼上 Discord Webhook 網址。");
    }
    Ok(json!({"label":name,"webhookUrl":url,"previousId":previous}))
}

fn line() -> Div {
    div().flex().items_center().gap(px(8.))
}

impl Board {
    pub(crate) fn discord_pending(&self) -> bool {
        self.discord.pending
    }

    pub(crate) fn discord_clear(&mut self) {
        self.discord.adding = false;
        self.discord.highlight = None;
        self.discord.editing = None;
        self.discord.removing = None;
        self.discord.error.clear();
        self.set(NAME, "");
        self.set(URL, "");
    }

    fn discord_change(&mut self, action: &str, value: Value) {
        self.discord.pending = true;
        self.request(
            "data:discord-change",
            vec![json!(action), value],
            &format!("discord:changed:{action}"),
        );
    }

    pub(crate) fn discord_event(&mut self, tag: &str, result: &Value, _: &mut Context<Self>) {
        if tag == "discord:retried" {
            self.discord.pending = false;
            if result["ok"] == false {
                self.notice = result["message"]
                    .as_str()
                    .unwrap_or("無法重送，請先查看 Discord 頻道。")
                    .into();
            }
            return;
        }
        let Some(action) = tag.strip_prefix("discord:changed:") else {
            return;
        };
        self.discord.pending = false;
        if result["ok"] != true || !result["value"]["discord"].is_object() {
            let message = result["message"]
                .as_str()
                .unwrap_or("無法儲存 Discord 設定。");
            if self.panel == "discord" {
                self.discord.error = message.into();
            } else {
                self.notice = message.into();
            }
            return;
        }
        self.data["discord"] = result["value"]["discord"].clone();
        // The worker resets its previous receipt on a successful mutation.
        self.bg["delivery"] = Value::Null;
        self.discord_clear();
        if action == "set-delivery" && self.panel == "destinations" {
            self.panel.clear();
        }
    }

    pub(crate) fn discord_action(&mut self, action: &str, _: &mut Window, cx: &mut Context<Self>) {
        if self.discord.pending {
            return;
        }
        if action == "discord:help" {
            cx.open_url("https://support.discord.com/hc/zh-tw/articles/228383668");
            return;
        }
        if action == "discord:cancel" {
            self.discord_clear();
            return;
        }
        if self.bg["delivery"]["state"] == "sending" {
            self.notice = "正在傳送，請稍後再變更目的地。".into();
            return;
        }
        self.discord.error.clear();
        if let Some(round) = action.strip_prefix("discord:retry:") {
            let status = &self.bg["delivery"];
            if current_round(&self.room, self.solo()) == Some(round)
                && status["round"] == round
                && status["retry"] == true
                && self.bg["offline"] != true
                && active(&self.data["discord"]).is_some()
            {
                self.discord.pending = true;
                self.request(
                    "app:background",
                    vec![json!("discord"), json!(round)],
                    "discord:retried",
                );
            }
            return;
        }
        if action == "discord:picker" {
            self.discord.highlight = None;
            let settings = &self.data["discord"];
            let index = destinations(settings)
                .iter()
                .position(|d| {
                    settings["enabled"] == true && d["id"] == settings["activeDestinationId"]
                })
                .unwrap_or(0);
            self.discord.scroll.scroll_to_item(index);
            self.panel = if destinations(&self.data["discord"]).is_empty() {
                "discord"
            } else {
                "destinations"
            }
            .into();
            return;
        }
        if self.panel == "destinations" {
            if let Some(id) = action.strip_prefix("discord:choose:") {
                let settings = &self.data["discord"];
                if (id == "off" && active(settings).is_none())
                    || (active(settings).is_some() && settings["activeDestinationId"] == id)
                {
                    self.panel.clear();
                } else if id == "off" || destinations(settings).iter().any(|d| d["id"] == id) {
                    self.discord_change(
                        "set-delivery",
                        if id == "off" { Value::Null } else { json!(id) },
                    );
                }
            }
            return;
        }
        if self.panel != "discord" {
            return;
        }
        if let Some(id) = &self.discord.removing {
            match action {
                "discord:keep" => self.discord.removing = None,
                "discord:confirm" if id == "all" => self.discord_change("clear", Value::Null),
                "discord:confirm" => self.discord_change("remove", json!(id)),
                _ => {}
            }
            return;
        }
        if action == "discord:add" {
            self.discord_clear();
            self.discord.adding = true;
        } else if let Some(id) = action.strip_prefix("discord:edit:") {
            if let Some(item) = destinations(&self.data["discord"])
                .iter()
                .find(|row| row["id"] == id)
            {
                let name = item["label"].as_str().unwrap_or_default().to_owned();
                self.discord.editing = Some(id.into());
                self.set(NAME, name);
                self.set(URL, "");
            }
        } else if let Some(id) = action.strip_prefix("discord:remove:") {
            self.discord.removing = Some(id.into());
        } else if matches!(action, "discord:save" | NAME | URL) {
            match editor_payload(
                &self.get(NAME),
                &self.get(URL),
                self.discord.editing.as_deref(),
            ) {
                Ok(payload) => self.discord_change("configure", payload),
                Err(message) => self.discord.error = message.into(),
            }
        }
    }

    pub(crate) fn picker_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        let rows = destinations(&self.data["discord"]);
        let count = rows.len() + 2;
        let current = self.discord.highlight.unwrap_or_else(|| {
            if active(&self.data["discord"]).is_none() {
                return 0;
            }
            rows.iter()
                .position(|d| d["id"] == self.data["discord"]["activeDestinationId"])
                .map_or(0, |i| i + 1)
        });
        let index = match key {
            "up" => (current + count - 1) % count,
            "down" => (current + 1) % count,
            "enter" | "space" => {
                let action = if current == 0 {
                    "discord:choose:off".to_owned()
                } else if current > rows.len() {
                    "discord".to_owned()
                } else {
                    format!(
                        "discord:choose:{}",
                        rows[current - 1]["id"].as_str().unwrap_or_default()
                    )
                };
                self.act(&action, w, cx);
                return;
            }
            _ => return,
        };
        self.discord.highlight = Some(index);
        if !rows.is_empty() {
            self.discord
                .scroll
                .scroll_to_item(index.saturating_sub(1).min(rows.len() - 1));
        }
        cx.notify()
    }
    fn picker(&self, cx: &mut Context<Self>) -> Div {
        let c = self.board_colors();
        let settings = &self.data["discord"];
        let rows = destinations(settings);
        let off = active(settings).is_none();
        let mut option = |i: usize, icon: &str, label: &str, selected: bool, action: String| {
            let highlighted = self.discord.highlight == Some(i);
            let mut item = line()
                .id(("destination", i))
                .on_hover(self.preview_hover(format!("destination-{i}"), cx))
                .h(px(40.))
                .px(px(11.))
                .rounded(px(9.))
                .cursor_pointer()
                .when(selected, |s| s.bg(rgb(c.bg)))
                .when(highlighted, |s| s.bg(rgb(c.hover)))
                .hover(move |s| s.bg(rgb(c.hover)))
                .active(|s| s.opacity(0.72))
                .on_click(cx.listener(move |b, _, w, cx| b.act(&action, w, cx)))
                .child(self.action_icon(&format!("destination-{i}"), icon, 17., c.muted));
            if icon == "send" {
                item = item.child(
                    self.label("自動傳送到")
                        .text_color(rgb(c.muted))
                        .text_size(px(13.))
                        .flex_none(),
                );
            }
            item.child(
                self.label(label)
                    .font_weight(if selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .min_w(px(0.))
                    .flex_1()
                    .truncate(),
            )
            .when(selected, |s| s.child(self.sym("check")))
        };
        let mut list = div()
            .id("targets")
            .max_h(px(240.))
            .overflow_y_scroll()
            .track_scroll(&self.discord.scroll);
        for (i, d) in rows.iter().enumerate() {
            let Some(id) = d["id"].as_str() else { continue };
            list = list.child(option(
                i + 1,
                "send",
                d["label"].as_str().unwrap_or_default(),
                !off && settings["activeDestinationId"] == id,
                format!("discord:choose:{id}"),
            ));
        }
        self.menu_surface()
            .child(
                self.label("從下次抽籤開始套用")
                    .text_size(px(12.))
                    .px_3()
                    .py_1()
                    .text_color(rgb(self.board_colors().muted)),
            )
            .child(option(
                0,
                "pause",
                "不自動傳送",
                off,
                "discord:choose:off".into(),
            ))
            .child(self.rule())
            .child(list)
            .child(self.rule())
            .child(option(
                rows.len() + 1,
                "settings",
                "管理 Discord 頻道",
                false,
                "discord".into(),
            ))
    }
    pub(crate) fn discord_bar(&self, cx: &mut Context<Self>) -> Div {
        let settings = &self.data["discord"];
        let offline = self.bg["offline"] == true;
        let guest = self.room["room"].is_object()
            && self.room["room"]["closed"] != true
            && self.room["room"]["hostId"] != self.room["memberId"];
        let selected = active(settings);
        let enabled = selected.is_some() && !offline && !guest;
        let (ink, bg, border) = match (enabled, self.dark) {
            (true, true) => (0x88e5b4, 0x15362e, 0x387455),
            (true, false) => (0x116845, 0xe9f8ef, 0x9ed9b9),
            (false, true) => (0xafb6bd, 0x23262b, 0x41454a),
            (false, false) => (0x5d636b, 0xf1f2f3, 0xdedfe2),
        };
        let text = if self.discord.pending {
            "處理中…"
        } else if selected.is_some() && offline {
            "離線，已暫停傳送"
        } else if selected.is_some() && guest {
            "僅主持人可傳送"
        } else if selected.is_some() {
            "抽籤後自動傳送"
        } else if destinations(settings).is_empty() {
            "設定 Discord"
        } else {
            "不自動傳送"
        };
        let icon = |name: &str, n| {
            svg()
                .data(crate::ui::art::icon(name))
                .size(px(n))
                .text_color(rgb(ink))
        };
        let mut trigger = line()
            .id("discord-picker")
            .on_hover(self.preview_hover("discord:picker", cx))
            .rounded_full()
            .px(px(12.))
            .h(px(38.))
            .border_1()
            .border_color(rgb(border))
            .bg(rgb(bg))
            .text_color(rgb(ink))
            .text_size(px(13.))
            .cursor_pointer()
            .hover(move |s| s.border_color(rgb(ink)))
            .on_click(cx.listener(|board, _, window, cx| board.act("discord:picker", window, cx)))
            .child(self.action_icon("discord:picker", "discord", 18., ink));
        if enabled {
            trigger = trigger.child(div().size(px(8.)).rounded_full().bg(rgb(0x1bb879)));
        }
        trigger = trigger.child(div().whitespace_nowrap().child(text));
        if enabled {
            trigger = trigger.child(
                div()
                    .max_w(px(112.))
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(selected.unwrap_or_default().to_owned()),
            );
        }
        let expanded = self.panel == "destinations";
        let mut bar =
            line()
                .relative()
                .child(trigger.child(icon("chevron", 14.).with_transformation(
                    Transformation::rotate(radians(if expanded {
                        std::f32::consts::PI
                    } else {
                        0.
                    })),
                )));
        if expanded {
            bar = bar.child(deferred(
                div()
                    .absolute()
                    .bottom(px(46.))
                    .left_0()
                    .w(px(294.))
                    .child(self.enter(self.picker(cx), "discord-options")),
            ));
        }
        let status = &self.bg["delivery"];
        if let Some(round) = current_round(&self.room, self.solo()) {
            if enabled && status["round"] == round {
                let note = match status["state"].as_str() {
                    Some("sent") => "本輪已傳送",
                    Some("sending") => "傳送中…",
                    Some("error") => "傳送未確認",
                    _ => "",
                };
                bar = bar.child(div().text_size(px(12.)).text_color(rgb(ink)).child(note));
                if status["retry"] == true {
                    bar = bar.child(self.btn("重送", format!("discord:retry:{round}"), cx));
                }
            }
        }
        bar
    }

    pub(crate) fn discord_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut body = div().flex().flex_col().gap(px(10.)).w_full();
        let settings = &self.data["discord"];
        let rows = destinations(settings);
        if !self.discord.error.is_empty() {
            body = body.child(self.label(self.discord.error.clone()));
        }
        if let Some(id) = &self.discord.removing {
            let item = rows
                .iter()
                .find(|d| d["id"] == id.as_str())
                .and_then(|d| d["label"].as_str())
                .map(|s| format!("「{s}」"))
                .unwrap_or_else(|| "全部 Webhook".into());
            return body
                .child(self.label(format!("從這台電腦移除{item}？Discord 頻道不會受到影響。")))
                .child(
                    line()
                        .child(self.btn("取消", "discord:keep", cx))
                        .child(self.btn("確認移除", "discord:confirm", cx)),
                );
        }
        if self.discord.pending {
            return body.child(self.label("正在處理 Discord 設定…"));
        }
        let status = &self.bg["delivery"];
        if status["state"] == "error"
            && current_round(&self.room, self.solo()).is_some_and(|id| status["round"] == id)
        {
            body = body.child(
                self.label(
                    status["message"]
                        .as_str()
                        .unwrap_or("請先檢查 Discord 頻道。"),
                ),
            );
        }
        if !rows.is_empty() && self.discord.editing.is_none() && !self.discord.adding {
            let c = self.board_colors();
            body = body.child(
                line()
                    .child(self.section("傳送目的地").flex_1())
                    .child(self.btn("新增 Webhook", "discord:add", cx)),
            );
            for d in rows {
                let Some(id) = d["id"].as_str() else { continue };
                let enabled = active(settings).is_some() && settings["activeDestinationId"] == id;
                let name = d["label"].as_str().unwrap_or_default();
                body = body.child(
                    line()
                        .p(px(9.))
                        .rounded(px(12.))
                        .bg(rgb(c.bg))
                        .child(self.sym("discord"))
                        .child(
                            self.label(name)
                                .font_weight(FontWeight::SEMIBOLD)
                                .flex_1()
                                .min_w(px(0.))
                                .truncate(),
                        )
                        .when(enabled, |r| {
                            r.child(
                                self.label("已選用")
                                    .text_size(px(13.))
                                    .text_color(rgb(if self.dark { 0x85dfa9 } else { 0x246a48 })),
                            )
                        })
                        .child(self.btn("編輯", format!("discord:edit:{id}"), cx))
                        .child(self.btn("移除", format!("discord:remove:{id}"), cx)),
                );
            }
            body = body.child(
                self.label("在抽籤頁左下角切換頻道，或選擇「不自動傳送」。")
                    .text_color(rgb(c.muted))
                    .text_size(px(13.)),
            );
            if rows.len() > 1 {
                body = body
                    .child(self.rule())
                    .child(line().justify_end().child(self.btn(
                        "移除所有已儲存的頻道",
                        "discord:remove:all",
                        cx,
                    )));
            }
            return body;
        }
        let editing = self.discord.editing.is_some();
        let mut footer = line().child(self.btn("儲存設定", "discord:save", cx));
        if editing || self.discord.adding {
            footer = footer.child(self.btn("取消", "discord:cancel", cx));
        }
        body.child(self.label(if editing {
            "編輯 Webhook"
        } else {
            "新增 Webhook"
        }))
        .child(self.input(NAME, "自訂名稱，例如「週末五排」", window, cx))
        .child(self.input(
            URL,
            if editing {
                "網址留空可沿用原設定"
            } else {
                "貼上 Discord Webhook 網址"
            },
            window,
            cx,
        ))
        .child(footer.child(self.btn("如何建立 Webhook", "discord:help", cx)))
        .child(self.label(if editing {
            "儲存不會傳送訊息。若這是目前選用的頻道，下次抽籤會套用新設定。"
        } else {
            "儲存後，請到抽籤頁左下角選擇此頻道，才會自動傳送分路結果。"
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn receipt_follows_visible_round_only() {
        let solo = json!({"result":[{}],"round":"solo"});
        let mut room = json!({"room":{"result":{"id":"room"}}});
        assert_eq!(current_round(&Value::Null, &solo), Some("solo"));
        assert_eq!(current_round(&room, &solo), Some("room"));
        room["room"]["result"]["archived"] = json!(true);
        assert_eq!(current_round(&room, &solo), None);
        assert_eq!(
            current_round(&Value::Null, &json!({"result":[],"round":"solo"})),
            None
        );
    }
    #[::core::prelude::v1::test]
    fn only_enabled_existing_destination_is_highlighted() {
        let mut settings = json!({"enabled":false,"activeDestinationId":"a","destinations":[{"id":"a","label":"好友"}]});
        assert_eq!(active(&settings), None);
        settings["enabled"] = json!(true);
        assert_eq!(active(&settings), Some("好友"));
        settings["activeDestinationId"] = json!("deleted");
        assert_eq!(active(&settings), None);
    }
    #[::core::prelude::v1::test]
    fn editing_keeps_secret_in_worker_and_rejects_accidental_paste_as_name() {
        assert!(
            editor_payload("https://discord.com/api/webhooks/123/fake", "", Some("123")).is_err()
        );
        assert!(editor_payload("好友", "", None).is_err());
        assert_eq!(
            editor_payload(" 好友 ", "", Some("123")).unwrap(),
            json!({"label":"好友","previousId":"123","webhookUrl":""})
        );
    }
}
