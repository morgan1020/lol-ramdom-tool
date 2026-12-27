use crate::*;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};

impl Board {
    pub(crate) fn sync_theme(&self, cx: &mut App) {
        self.board_colors().sync_theme(cx)
    }
    pub fn label(&self, text: impl Into<String>) -> Div {
        self.board_colors().label(text)
    }
    pub fn btn(
        &self,
        label: impl Into<String>,
        action: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> Div {
        let action = action.into();
        let c = self.board_colors();
        let primary = matches!(
            action.as_str(),
            "discord:save"
                | "discord:add"
                | "ui:add"
                | "lobby:confirm"
                | "lobby:allow"
                | "rooms:confirm"
                | "rooms:create"
                | "stats:submit"
                | "rooms:draw"
                | "rooms:enable"
                | "update:setup"
                | "update:portable"
        );
        let primary = primary || action.starts_with("rooms:approve:");
        let danger = matches!(
            action.as_str(),
            "quit" | "discord:confirm" | "stats:clear" | "rooms:leave"
        ) || action.starts_with("discord:remove:")
            || action.starts_with("rooms:remove:")
            || action.starts_with("rooms:forget:");
        let subtle = danger
            || matches!(
                action.as_str(),
                "discord:help" | "discord:cancel" | "stats:folder" | "discord:edit" | "ui:more"
            )
            || action.starts_with("discord:edit:")
            || action.starts_with("ui:remove:");
        use morgan_ui::Button;
        let kind = if danger {
            Button::Danger
        } else if primary {
            Button::Primary
        } else if subtle {
            Button::Quiet
        } else {
            Button::Secondary
        };
        div().flex().child(
            c.button(format!("action-{action}"), label, kind)
                .on_click(cx.listener(move |b, _, w, cx| b.act(&action, w, cx))),
        )
    }
    pub(crate) fn enter(&self, surface: Div, key: &str) -> AnyElement {
        morgan_ui::ThemeColors::enter(self.motion && !self.ui.reduced, surface, key)
    }
    pub(crate) fn menu_surface(&self) -> Div {
        self.board_colors().menu_surface()
    }
    pub(crate) fn section(&self, name: &str) -> Div {
        self.board_colors().section(name)
    }
    pub(crate) fn rule(&self) -> Div {
        self.board_colors().rule()
    }
    pub(crate) fn sym(&self, key: &str) -> Svg {
        self.board_colors().sym(key)
    }
    pub(crate) fn switch_row(
        &self,
        label: &'static str,
        checked: bool,
        action: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let view = cx.entity().downgrade();
        self.board_colors()
            .switch_row(label, checked, action, move |_, w, cx| {
                let _ = view.update(cx, |b, cx| b.act(action, w, cx));
            })
    }
    fn nav(&self, icon: &str, label: &str, action: &'static str, cx: &mut Context<Self>) -> Div {
        let c = self.board_colors();
        div().child(
            c.nav(
                action,
                label,
                self.action_icon(&format!("nav-{action}"), icon, 17., c.muted),
            )
            .on_hover(self.preview_hover(format!("nav-{action}"), cx))
            .on_click(cx.listener(move |b, _, w, cx| b.act(action, w, cx))),
        )
    }
    pub fn get(&self, key: &str) -> String {
        self.values.get(key).cloned().unwrap_or_default()
    }
    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        self.fields.remove(key);
        self.values.insert(key.into(), value.into());
    }
    pub fn input(
        &mut self,
        key: &str,
        placeholder: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if !self.fields.contains_key(key) {
            let initial = self.get(key);
            let name = key.to_string();
            let field = if key.contains("multi") {
                let e = cx.new(|cx| {
                    TextareaState::new(w, cx)
                        .placeholder(placeholder.to_string())
                        .default_value(initial)
                });
                cx.subscribe_in(&e, w, move |b, e, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        b.values
                            .insert(name.clone(), e.read(cx).value().to_string());
                        cx.notify();
                    }
                })
                .detach();
                AnyInputState::Textarea(e)
            } else {
                let e = cx.new(|cx| {
                    InputState::new(w, cx)
                        .placeholder(placeholder.to_string())
                        .masked(key.contains("secret"))
                        .default_value(initial)
                });
                cx.subscribe_in(&e, w, move |b, e, event: &InputEvent, w, cx| match event {
                    InputEvent::Change => {
                        b.values
                            .insert(name.clone(), e.read(cx).value().to_string());
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => b.act(&name, w, cx),
                    _ => {}
                })
                .detach();
                AnyInputState::Input(e)
            };
            self.fields.insert(key.into(), field);
        }
        morgan_ui::input(&self.fields[key])
    }
    pub fn act(&mut self, a: &str, w: &mut Window, cx: &mut Context<Self>) {
        let previous = self.panel.clone();
        self.notice.clear();
        match a {
            "close" => {
                self.panel_history.clear();
                self.panel.clear()
            }
            "back" => self.panel = self.panel_history.pop().unwrap_or_default(),
            "settings" | "stats" | "discord" | "rooms" | "lobby" | "advanced" | "trusted"
            | "review" => self.panel = a.into(),
            "updates" => self.panel = a.into(),
            "update:check" => self.updates.start(&self.app, true),
            "update:setup" | "update:portable" | "update:page" => {
                if let Some(offer) = self.updates.offer() {
                    let kind = match a {
                        "update:setup" => Some(false),
                        "update:portable" => Some(true),
                        _ => None,
                    };
                    cx.open_url(&offer.url(kind));
                }
            }
            "theme" => {
                self.dark = !self.dark;
                self.sync_theme(cx);
                self.prefs["theme"] = json!(if self.dark { "dark" } else { "light" });
                self.save_prefs();
            }
            "motion" => {
                self.motion = !self.motion;
                self.prefs["motion"] = json!(self.motion);
                self.save_prefs();
            }
            "tray" => enqueue(&self.app, "app:minimize-to-tray", vec![]),
            "quit" => shell::quit(&self.app),
            "folder" => self.request("data:open-folder", vec![], "folder"),
            "retry-init" => self.request("data:initialize", vec![], "init"),
            _ if a.starts_with("close:") => {
                self.prefs["closeAction"] = json!(&a[6..]);
                self.save_prefs();
            }
            _ if a.starts_with("lobby:") => self.lobby_action(a, w, cx),
            _ if a.starts_with("rooms:") => self.rooms_action(a, w, cx),
            _ if a.starts_with("discord:") => self.discord_action(a, w, cx),
            _ if a.starts_with("ui:") => self.ui_action(a, w, cx),
            _ if a.starts_with("stats:") => self.statistics_action(a, w, cx),
            _ => {}
        }
        if self.motion && !cx.reduce_motion() {
            let key = if self.panel == "destinations" {
                "discord:picker".to_owned()
            } else if previous != self.panel && !self.panel.is_empty() {
                self.panel.clone()
            } else {
                a.to_owned()
            };
            if key != "ui:copy" {
                self.ui.icons.start(&key);
            }
        }
        if previous != self.panel {
            if previous.is_empty() || self.panel.is_empty() {
                self.panel_history.clear();
            } else if matches!(previous.as_str(), "settings" | "trusted" | "advanced")
                && a != "back"
                && !matches!(a, "lobby:cancel" | "lobby:allow")
            {
                self.panel_history.push(previous.clone());
            }
            if previous == "ui:roster" {
                self.resume_empty();
            }
            if previous == "rooms" && a != "lobby" {
                self.reset_rooms_panel();
            }
            if previous == "lobby" {
                self.reset_lobby_prompt();
            }
            if previous == "discord" {
                self.discord_clear();
            }
            if previous == "stats" {
                self.statistics.reset();
            }
            self.fields.clear();
            w.focus(&self.focus, cx);
        }
        cx.notify()
    }
    fn update_panel(&self, cx: &mut Context<Self>) -> Div {
        let channel = if env!("CARGO_PKG_VERSION").contains('-') {
            "Beta 與正式版"
        } else {
            "正式版"
        };
        let mut panel = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.section(&format!(
                "目前版本 {}　·　{}",
                updates::current_label(),
                channel
            )))
            .child(self.label(self.updates.status()))
            .when(!self.updates.busy, |p| {
                p.child(self.btn("檢查更新", "update:check", cx))
            });
        if let Some(o) = self.updates.offer() {
            panel = panel
                .child(self.rule())
                .child(self.section(&format!("{} 更新內容", o.label())));
            if !o.notes.is_empty() {
                panel = panel.child(self.label(o.notes.clone()))
            }
            let mut actions = div().flex().flex_wrap().gap(px(8.));
            if o.has(false) {
                actions = actions.child(self.btn("下載安裝版", "update:setup", cx))
            }
            if o.has(true) {
                actions = actions.child(self.btn("下載免安裝版", "update:portable", cx))
            }
            panel = panel.child(actions.child(self.btn("在 GitHub 查看", "update:page", cx)));
        }
        panel
            .child(self.rule())
            .child(self.label("每天自動向 GitHub 檢查一次。下載會開啟瀏覽器，請自行安裝。"))
    }
    fn settings(&self, cx: &mut Context<Self>) -> Div {
        let c = self.board_colors();
        let mut choices = div()
            .flex()
            .rounded(px(12.))
            .bg(rgb(c.bg))
            .p(px(3.))
            .gap(px(3.));
        for (k, t) in [
            ("ask", "每次詢問"),
            ("tray", "縮到系統匣"),
            ("quit", "完全結束"),
        ] {
            let selected = self.prefs["closeAction"].as_str().unwrap_or("ask") == k;
            choices = choices.child(
                self.label(t)
                    .id(k)
                    .text_center()
                    .flex_1()
                    .rounded(px(9.))
                    .py(px(6.))
                    .cursor_pointer()
                    .when(selected, |s| {
                        s.bg(rgb(c.paper))
                            .shadow_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!selected, |s| {
                        s.text_color(rgb(c.muted))
                            .hover(move |s| s.bg(rgb(c.hover)))
                    })
                    .on_click(cx.listener(move |b, _, w, cx| b.act(&format!("close:{k}"), w, cx))),
            );
        }
        let active = self.room_active() && !self.room["localSession"].is_null();
        let apply = if active {
            self.room["autoApply"] == true
        } else {
            self.prefs["autoApplyRoles"] == true
        };
        let mut panel = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(self.section("遊戲整合"))
            .child(self.switch_row("自動讀取 LoL 大廳", self.following(), "lobby:follow", cx))
            .child(self.switch_row(
                "抽籤後自動套用我的分路",
                apply,
                if active { "rooms:auto" } else { "lobby:apply" },
                cx,
            ))
            .child(self.rule())
            .child(self.section("好友同步"))
            .child(self.sync_settings(cx))
            .child(self.nav(
                "shield",
                &format!(
                    "已配對的好友　{}",
                    self.room["trustedPeers"].as_array().map_or(0, Vec::len)
                ),
                "trusted",
                cx,
            ))
            .child(self.rule())
            .child(self.section("外觀與行為"))
            .child(self.switch_row("介面與抽籤動畫", self.motion, "motion", cx))
            .child(self.label("關閉視窗時").mt_1())
            .child(choices)
            .child(self.rule())
            .child(self.nav(
                "refresh",
                &self.updates.offer().map_or_else(
                    || format!("軟體更新　{}", updates::current_label()),
                    |o| format!("有可用更新　{}", o.label()),
                ),
                "updates",
                cx,
            ))
            .child(self.nav("settings", "進階設定", "advanced", cx));
        if self.room_active() && self.room["groupMode"] != true {
            panel = panel.child(self.btn("退出舊版連線", "rooms:leave", cx));
        }
        panel
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if e.is_held {
            return;
        }
        let key = e.keystroke.key.as_str();
        #[cfg(feature = "smoke")]
        if std::env::var_os("GPUI_SMOKE_BENCH").is_some() {
            match key {
                "f18" => {
                    self.set("rooms:url", "");
                    return;
                }
                "f17" => {
                    self.set("rooms:url", "ws://127.0.0.1:8787/rooms");
                    return;
                }
                "f13" => {
                    self.request("test:fixture",vec![json!({"localPlayerId":"one","players":[{"id":"one","name":"小麥#TW","isLeader":true},{"id":"two","name":"小花#TW"}]})],"fixture");
                    return;
                }
                "f14" | "f15" => {
                    let state = json!({"connection":if key=="f14"{"connected"}else{"reconnecting"},"groupMode":true,"memberId":"one","localIsHost":true,"room":{"hostId":"one","lobbySynced":true,"members":[{"id":"one","name":"小麥#TW","approved":true,"connected":true},{"id":"two","name":"小花#TW","approved":true,"connected":true},{"id":"three","name":"小明#TW","approved":true,"connected":false}]}});
                    self.event("sync-room:state", &state, cx);
                    return;
                }
                "f16" => {
                    self.event("sync-room:state", &Value::Null, cx);
                    return;
                }
                "f1" => return self.act("settings", w, cx),
                "f2" => return self.act("stats", w, cx),
                "f3" => return self.act("discord:picker", w, cx),
                "f4" => return self.act("trusted", w, cx),
                "f5" => return self.act("advanced", w, cx),
                "f6" => return self.act("ui:roster", w, cx),
                "f7" => return self.act("ui:heroes", w, cx),
                "f12" => return self.act("ui:pool", w, cx),
                "f8" => return self.act("tray", w, cx),
                "f9" => return self.act("quit", w, cx),
                "f10" => return self.act("theme", w, cx),
                "f11" => {
                    let _ = std::fs::write("interactive.tick", b"ok");
                    return;
                }
                _ => {}
            }
        }
        if self.panel == "destinations" && key != "escape" {
            return self.picker_key(key, w, cx);
        }
        if key == "escape" {
            self.act("back", w, cx)
        } else if self.ready && self.panel.is_empty() && matches!(key, "enter" | "space") {
            self.act("ui:draw", w, cx)
        }
    }
}
impl Render for Board {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ui.reduced = cx.reduce_motion();
        if self.ui.icons.tick(self.motion && !self.ui.reduced) {
            w.request_animation_frame();
        }
        let colors = self.board_colors();
        let (bg, fg) = (colors.paper, colors.ink);
        let mut root = div()
            .relative()
            .size_full()
            .bg(rgb(bg))
            .text_color(rgb(fg))
            .font_family(morgan_ui::FONT)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key));
        if !self.ready {
            return root
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(self.label(if self.notice.is_empty() {
                    "正在載入…"
                } else {
                    &self.notice
                }))
                .child(self.btn("重新載入", "retry-init", cx))
                .child(morgan_ui::caption_buttons(colors, w).h(px(ui::TOOLBAR_HEIGHT)));
        }
        root = root.child(self.render_board(w, cx));
        if matches!(self.panel.as_str(), "destinations" | "ui:role") {
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .id("dismiss-picker")
                    .occlude()
                    .on_click(cx.listener(|b, _, w, cx| b.act("close", w, cx))),
            );
        } else if !self.panel.is_empty() {
            let (title, body) = match self.panel.as_str() {
                "settings" => ("設定", self.settings(cx)),
                "updates" => ("軟體更新", self.update_panel(cx)),
                "stats" => ("歷史統計", self.statistics_panel(w, cx)),
                "discord" => ("管理 Discord 頻道", self.discord_panel(w, cx)),
                "rooms" => ("確認操作", self.rooms_panel(w, cx)),
                "advanced" => ("進階設定", self.rooms_panel(w, cx)),
                "trusted" => ("已配對的好友", self.rooms_panel(w, cx)),
                "review" => ("確認新隊伍", self.team_review(cx)),
                "lobby" => (self.lobby_title(), self.lobby_panel(w, cx)),
                p => {
                    let t = match p {
                        "ui:pool" => "英雄池",
                        "ui:roster" => "手動名單",
                        _ => "指定分路",
                    };
                    (t, self.ui_panel(w, cx))
                }
            };
            let width = if self.panel == "settings" {
                428.
            } else if matches!(self.panel.as_str(), "stats" | "rooms" | "ui:pool") {
                700.
            } else {
                530.
            };
            let card = div().child(
                colors
                    .dialog("dialog", width)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .when(!self.panel_history.is_empty(), |s| {
                                s.child(
                                    div()
                                        .id("dialog-back")
                                        .cursor_pointer()
                                        .rounded_full()
                                        .p(px(6.))
                                        .hover(move |s| s.bg(rgb(colors.hover)))
                                        .child(self.sym("chevron").with_transformation(
                                            Transformation::rotate(radians(
                                                std::f32::consts::FRAC_PI_2,
                                            )),
                                        ))
                                        .on_click(cx.listener(|b, _, w, cx| b.act("back", w, cx))),
                                )
                            })
                            .child(self.action_icon(
                                &self.panel,
                                match self.panel.as_str() {
                                    "settings" => "settings",
                                    "stats" => "stats",
                                    "trusted" => "shield",
                                    "advanced" => "settings",
                                    "updates" => "refresh",
                                    "discord" => "discord",
                                    "ui:pool" => "pool",
                                    _ => "users",
                                },
                                21.,
                                colors.muted,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::BOLD)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .id("dialog-close")
                                    .cursor_pointer()
                                    .p(px(7.))
                                    .rounded_full()
                                    .hover(move |s| s.bg(rgb(bg)).opacity(0.65))
                                    .child(self.sym("close"))
                                    .on_click(cx.listener(|b, _, w, cx| b.act("close", w, cx))),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("scroll-{}", self.panel)))
                            .max_h(w.viewport_size().height - px(190.))
                            .overflow_y_scroll()
                            .child(body),
                    ),
            );
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .id("overlay")
                            .occlude()
                            .bg(rgba(0x12172266))
                            .on_click(cx.listener(|b, _, w, cx| b.act("close", w, cx))),
                    )
                    .child(self.enter(card, &self.panel)),
            );
        }
        let msg = [
            Some(self.notice.as_str()),
            self.bg["warning"].as_str(),
            self.bg["problem"].as_str(),
        ]
        .into_iter()
        .flatten()
        .find(|s| !s.is_empty())
        .unwrap_or_default();
        if !msg.is_empty() {
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(34.))
                    .left(px(15.))
                    .right(px(15.))
                    .flex()
                    .justify_center()
                    .child(colors.toast(msg.to_string())),
            )
        }
        root.child(morgan_ui::caption_buttons(colors, w).h(px(ui::TOOLBAR_HEIGHT)))
    }
}
