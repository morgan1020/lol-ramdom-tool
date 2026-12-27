//! GPUI board. Snapshot values never include Webhook credentials.
pub(crate) use morgan_ui::art;
mod chrome;
mod motion;
mod source;
use crate::{
    rules::{self, ROLES},
    Board,
};
use gpui_kit::{prelude::*, *};
use serde_json::Value;
use std::{sync::Arc, time::Instant};

// GPUI tints SVGs as alpha masks. Preserve the secondary lane strokes as lighter ink.
pub(crate) fn lane_glyph(i: usize) -> &'static [u8] {
    static LANES: std::sync::LazyLock<[String; 5]> = std::sync::LazyLock::new(|| {
        [
            include_str!("../../assets/roles/svg/position-top.svg"),
            include_str!("../../assets/roles/svg/position-jungle.svg"),
            include_str!("../../assets/roles/svg/position-middle.svg"),
            include_str!("../../assets/roles/svg/position-bottom.svg"),
            include_str!("../../assets/roles/svg/position-utility.svg"),
        ]
        .map(|src| src.replace(r#"class="accent""#, r#"opacity="0.35""#))
    });
    LANES[i].as_bytes()
}
pub(crate) const TOOLBAR_HEIGHT: f32 = 64.;
const POS: [&str; 6] = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "SUPPORT", "ALL"];
const NAMES: [&str; 6] = ["上路", "打野", "中路", "下路", "輔助", "不限路線"];

#[derive(Default)]
pub(crate) struct Ui {
    role: Option<(usize, Value, bool)>,
    spin: Option<Instant>,
    fan: chrome::Fan,
    pub(crate) icons: motion::Icons,
    pub(crate) reduced: bool,
    copied: Option<String>,
    position: usize,
    champion: Value,
    portrait: Option<Arc<Image>>,
    recent_limit: usize,
    player_hint: Option<(String, &'static str)>,
}
impl Ui {
    pub(crate) fn reveal(&mut self) {
        self.spin = Some(Instant::now());
        self.copied = None;
    }
    fn tick(&self, motion: bool) -> f32 {
        if motion {
            if let Some(s) = self.spin {
                return s.elapsed().as_secs_f32() * 1000.;
            }
        }
        1000.
    }
}

use morgan_ui::{col, ico, row, txt, ThemeColors};
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn results(board: &Value) -> &[Value] {
    let r = &board["result"];
    list(r.get("results").unwrap_or(r))
}
fn order(v: &Value) -> usize {
    ROLES.iter().position(|&r| v["main"] == r).unwrap_or(5)
}
fn format_copy(results: &[Value]) -> String {
    if results.is_empty() {
        return String::new();
    }
    let labels = rules::labels(&Value::Array(results.to_vec()));
    let mut rows: Vec<_> = results.iter().collect();
    rows.sort_by_key(|v| order(v));
    let mut s = String::from("### 英雄聯盟分路結果");
    for r in rows {
        let label = text(&labels[text(&r["name"])]);
        s.push_str(&format!("\n> **{label}**　{}", text(&r["main"])));
        let second = text(&r["secondary"]);
        if !second.is_empty() {
            s.push('／');
            s.push_str(second);
        }
    }
    s
}

impl Board {
    pub(crate) fn preview_hover(
        &self,
        key: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let key = key.into();
        let board = cx.entity().downgrade();
        move |over, _, cx| {
            let _ = board.update(cx, |b, cx| {
                if *over && b.motion && !cx.reduce_motion() && b.ui.icons.start(&key) {
                    cx.notify();
                }
            });
        }
    }
    fn current_board(&self) -> &Value {
        if self.room_active() {
            self.room_board()
        } else {
            self.solo()
        }
    }
    fn can_edit(&self, i: usize) -> bool {
        if self.room_active() {
            self.room_can_pick(i)
        } else {
            !self.solo_locked()
        }
    }
    fn copy_text(&self) -> String {
        if self.hero {
            text(&self.ui.champion["name"]).to_string()
        } else {
            format_copy(results(self.current_board()))
        }
    }
    pub(crate) fn ui_event(&mut self, tag: &str, v: &Value, _cx: &mut Context<Self>) {
        if tag == "ui:remember" && v["ok"] != true {
            self.notice = v["message"].as_str().unwrap_or("儲存玩家失敗").into();
        }
    }
    pub(crate) fn ui_action(&mut self, action: &str, w: &mut Window, cx: &mut Context<Self>) {
        let editable = !self.room_active() && !self.using_lobby() && !self.solo_locked();
        let rolling = self.ui.tick(self.motion && !cx.reduce_motion()) < 800.;
        match action {
            "ui:heroes" | "ui:roles" => {
                self.hero = action == "ui:heroes";
                self.ui.spin = None;
                self.ui.copied = None;
            }
            "ui:pool" => {
                self.set("ui:search", "");
                self.panel = action.into();
            }
            "ui:roster" if editable => {
                self.hold_manual();
                self.set("ui:add", "");
                self.ui.recent_limit = 20;
                self.panel = action.into();
            }
            "ui:more" if editable => self.ui.recent_limit += 20,
            "ui:copy" if !rolling => {
                let s = self.copy_text();
                if !s.is_empty() {
                    // Isolated UI smoke exercises the acknowledgment without touching the desktop clipboard.
                    if !cfg!(feature = "smoke") || std::env::var_os("GPUI_SMOKE_MENU").is_none() {
                        cx.write_to_clipboard(ClipboardItem::new_string(s.clone()));
                    }
                    self.ui.copied = Some(s);
                }
            }
            "ui:draw" if !rolling && self.panel.is_empty() => {
                if self.hero {
                    match rules::draw_champion(POS[self.ui.position]) {
                        Err(e) => self.notice = e,
                        Ok(champion) => {
                            self.ui.champion = champion;
                            self.ui.portrait = None;
                            self.ui.reveal();
                            self.load_portrait(cx);
                        }
                    }
                } else if self.sync_interrupted() {
                    self.act("advanced", w, cx);
                } else if self.room_active() {
                    if self.team_changed() {
                        self.act("review", w, cx);
                    } else if self.room_host() {
                        self.act("rooms:draw", w, cx);
                    }
                } else if !self.solo_locked() {
                    if list(&self.solo()["players"]).is_empty() {
                        self.act(if editable { "ui:roster" } else { "lobby" }, w, cx);
                    } else {
                        self.act("lobby:draw", w, cx);
                    }
                }
            }
            "ui:add" if editable => {
                let n = self.get("ui:add");
                self.add_member(&n);
            }
            _ => {
                if let Some(s) = action.strip_prefix("ui:position:") {
                    if let Ok(i) = s.parse::<usize>() {
                        if i < POS.len() && i != self.ui.position {
                            self.ui.position = i;
                            self.ui.spin = None;
                            self.ui.champion = Value::Null;
                            self.ui.portrait = None;
                            self.set("ui:search", "");
                        }
                    }
                } else if let Some(n) = action.strip_prefix("ui:recent:").filter(|_| editable) {
                    self.add_member(n);
                } else if let Some(n) = action.strip_prefix("ui:remove:").filter(|_| editable) {
                    rules::remove(&mut self.manual, n);
                } else if let Some(i) = action
                    .strip_prefix("ui:pick:")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    if !rolling && self.can_edit(i) {
                        self.hold_manual();
                        self.ui.role = Some((
                            i,
                            self.current_board()["players"][i].clone(),
                            self.room_active(),
                        ));
                        self.panel = "ui:role".into();
                    }
                } else if let Some(role) = action.strip_prefix("ui:lock:") {
                    if let Some((i, p, room)) = self.ui.role.take() {
                        self.panel.clear();
                        let b = self.current_board();
                        if self.room_active() != room || p != b["players"][i] || !self.can_edit(i) {
                            self.notice = "隊伍已變更，請重新指定主位".into();
                        } else if owner(b, i, role).is_some() {
                            self.notice = "這個位置已有人指定".into();
                        } else if room {
                            self.act(&format!("rooms:role:{i}:{role}"), w, cx);
                        } else if let Err(e) =
                            rules::designate(self.solo_mut(), text(&p["name"]), role)
                        {
                            self.notice = e;
                        }
                    }
                }
            }
        }
    }
    fn add_member(&mut self, n: &str) {
        match rules::add(&mut self.manual, n) {
            Ok(()) => {
                self.set("ui:add", "");
                let Some(p) = list(&self.manual["players"]).last() else {
                    return;
                };
                let name = p["name"].clone();
                if self.data["stats"].get(text(&name)).is_none() {
                    self.request("data:remember-player", vec![name], "ui:remember");
                }
                if list(&self.manual["players"]).len() == 5 {
                    self.panel.clear();
                }
            }
            Err(e) => self.notice = e,
        }
    }

    fn load_portrait(&self, cx: &mut Context<Self>) {
        if cfg!(feature = "smoke") || !crate::external_allowed() {
            return;
        }
        let url = text(&self.ui.champion["imageUrl"]).to_owned();
        // Only fetch the image from the bundled Data Dragon snapshot. Failure
        // keeps the dice glyph and never holds up the result or its animation.
        if !url.starts_with("https://ddragon.leagueoflegends.com/cdn/") {
            return;
        }
        let fetch = url.clone();
        let task = cx.background_executor().spawn(async move {
            use std::io::Read;
            let client = reqwest::blocking::Client::builder()
                .timeout(std::time::Duration::from_secs(6))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .ok()?;
            let mut bytes = Vec::new();
            client
                .get(fetch)
                .send()
                .ok()?
                .error_for_status()
                .ok()?
                .take(262145)
                .read_to_end(&mut bytes)
                .ok()?;
            if bytes.len() > 262144 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                return None;
            }
            Some(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)))
        });
        cx.spawn(async move |this, cx| {
            if let Some(image) = task.await {
                let _ = this.update(cx, |s, cx| {
                    if s.ui.champion["imageUrl"] == url {
                        s.ui.portrait = Some(image);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}

fn owner<'a>(board: &'a Value, idx: usize, role: &str) -> Option<&'a str> {
    if role.is_empty() {
        return None;
    }
    list(&board["players"])
        .iter()
        .enumerate()
        .find_map(|(j, p)| {
            let n = text(&p["name"]);
            (idx != j && board["preferences"][n] == role).then_some(n)
        })
}
impl Board {
    pub(crate) fn board_colors(&self) -> ThemeColors {
        ThemeColors::new(self.dark)
    }
    fn pill(&self, action: impl Into<String>, cx: &mut Context<Self>) -> Stateful<Div> {
        let action = action.into();
        self.board_colors()
            .pill(format!("board-{action}"))
            .when(
                !matches!(action.as_str(), "ui:roles" | "ui:heroes")
                    && !(action == "ui:copy" && self.ui.copied.is_some()),
                |r| r.on_hover(self.preview_hover(action.clone(), cx)),
            )
            .on_click(cx.listener(move |s, _, w, cx| s.act(&action, w, cx)))
    }
    fn board_input(
        &mut self,
        key: &str,
        hint: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let fresh = !self.fields.contains_key(key);
        let field = self.input(key, hint, w, cx);
        if fresh {
            if let Some(state) = self.fields.get(key) {
                let focus = state.focus_handle(cx);
                w.on_next_frame(move |window, cx| window.focus(&focus, cx));
            }
        }
        field
    }
    pub(crate) fn ui_panel(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let c = self.board_colors();
        let mut body = col().gap(px(10.));
        match self.panel.as_str() {
            "ui:roster" => {
                if self.room_active() || self.using_lobby() || self.solo_locked() {
                    return body.child(self.label("目前無法編輯手動名單，請先確認隊伍來源。"));
                }
                let count = list(&self.manual["players"]).len();
                body = body.child(txt(format!("已加入 {count} / 5 人"), 14., c.muted));
                if count < 5 {
                    body = body.child(
                        row()
                            .gap(px(10.))
                            .child(div().flex_1().child(self.board_input(
                                "ui:add",
                                "輸入玩家名稱或 Riot ID",
                                w,
                                cx,
                            )))
                            .child(self.btn("加入", "ui:add", cx)),
                    );
                }
                if count == 5 {
                    body = body.child(txt(
                        "名單已滿。要換人，請先移除一位玩家再加入。",
                        13.,
                        c.muted,
                    ));
                }
                for p in list(&self.manual["players"]) {
                    let n = text(&p["name"]);
                    body = body.child(
                        row()
                            .gap(px(10.))
                            .child(txt(n.to_string(), 15., c.ink).flex_1().truncate())
                            .child(self.btn("移除", format!("ui:remove:{n}"), cx)),
                    );
                }
                if count < 5 {
                    let q = self.get("ui:add").trim().to_lowercase();
                    let mut recent = row().flex_wrap().gap(px(6.));
                    let names = rules::sorted_names(&self.data["stats"])
                        .into_iter()
                        .filter(|name| {
                            name.to_lowercase().contains(&q)
                                && !list(&self.manual["players"])
                                    .iter()
                                    .any(|p| p["name"] == name.as_str())
                        })
                        .take(self.ui.recent_limit + 1)
                        .collect::<Vec<_>>();
                    let labels = rules::labels(&serde_json::json!(names));
                    for name in names.iter().take(self.ui.recent_limit) {
                        recent = recent.child(
                            self.btn(
                                text(&labels[name.as_str()]),
                                format!("ui:recent:{name}"),
                                cx,
                            )
                            .max_w(px(300.))
                            .overflow_hidden(),
                        );
                    }
                    if !names.is_empty() {
                        body = body.child(txt("歷史玩家", 13., c.muted)).child(recent);
                    }
                    if names.len() > self.ui.recent_limit {
                        body = body.child(self.btn("顯示更多玩家", "ui:more", cx));
                    }
                }
                body.child(self.btn("完成", "close", cx))
            }
            "ui:pool" => {
                let query = self.get("ui:search");
                let pool = rules::champions(POS[self.ui.position], &query);
                body = body
                    .child(
                        txt(
                            format!("{} · {} 位英雄", NAMES[self.ui.position], pool.len()),
                            19.,
                            c.ink,
                        )
                        .font_weight(FontWeight::BOLD),
                    )
                    .child(div().id("pool-positions").child(self.position_picker(cx)))
                    .child(self.board_input("ui:search", "搜尋英雄名稱或代號", w, cx))
                    .child(txt(
                        format!("分路資料版本 {}", rules::champion_version()),
                        12.,
                        c.muted,
                    ));
                if pool.is_empty() {
                    return body.child(self.label("找不到相符的英雄。"));
                }
                let mut grid = row().flex_wrap().gap(px(6.));
                for v in pool {
                    grid = grid.child(
                        txt(text(&v["name"]).to_owned(), 14., c.ink)
                            .w(px(98.))
                            .py(px(6.))
                            .text_center(),
                    );
                }
                body.child(grid)
            }
            _ => body,
        }
    }
    fn role_menu(&self, cx: &mut Context<Self>) -> Div {
        let c = self.board_colors();
        let mut body = self.menu_surface();

        let Some((idx, player, room)) = &self.ui.role else {
            return body;
        };
        let board = self.current_board();
        if self.room_active() != *room || board["players"][*idx] != *player || !self.can_edit(*idx)
        {
            return body.child(self.label("隊伍已變更，請關閉後重試。"));
        }
        let labels = rules::labels(&board["players"]);
        let n = text(&player["name"]);
        let lock = text(&board["preferences"][n]);
        body = body.child(
            txt(
                format!(
                    "{}的{}主位",
                    text(&labels[n]),
                    if results(board).is_empty() {
                        ""
                    } else {
                        "下輪"
                    }
                ),
                14.,
                c.ink,
            )
            .font_weight(FontWeight::BOLD)
            .px(px(10.))
            .py(px(6.))
            .truncate(),
        );
        for (idx_role, r) in ROLES.iter().copied().chain([""]).enumerate() {
            let icon = if r.is_empty() {
                art::icon("shuffle")
            } else {
                lane_glyph(idx_role)
            };
            let caption = if r.is_empty() { "隨機" } else { r };
            if let Some(name) = owner(board, *idx, r) {
                body = body.child(
                    row()
                        .px(px(13.))
                        .gap(px(8.))
                        .h(px(33.))
                        .child(svg().data(icon).size(px(18.)).text_color(rgb(c.muted)))
                        .child(
                            txt(
                                format!("{caption}　已由 {} 指定", text(&labels[name])),
                                14.,
                                c.muted,
                            )
                            .truncate(),
                        ),
                );
            } else {
                let mut option = self
                    .pill(format!("ui:lock:{r}"), cx)
                    .h(px(33.))
                    .rounded(px(8.))
                    .justify_start()
                    .child(self.moving_glyph(
                        &format!("ui:lock:{r}"),
                        if r.is_empty() { "shuffle" } else { "role" },
                        icon,
                        18.,
                        c.ink,
                    ))
                    .child(txt(caption, 15., c.ink));
                if r == lock {
                    option = option
                        .bg(rgb(c.soft))
                        .child(div().flex_1())
                        .child(ico("check", 17., c.gold));
                }
                body = body.child(option);
            }
        }
        body
    }
    fn position_picker(&self, cx: &mut Context<Self>) -> Div {
        let c = self.board_colors();
        let mut picker = row().flex_wrap().gap(px(4.));
        for i in [5, 0, 1, 2, 3, 4] {
            let active = self.ui.position == i;
            let color = if active { c.gold } else { c.muted };
            let glyph = if i == 5 {
                art::icon("shuffle")
            } else {
                lane_glyph(i)
            };
            let mut button = self
                .pill(format!("ui:position:{i}"), cx)
                .child(self.moving_glyph(
                    &format!("ui:position:{i}"),
                    if i == 5 { "shuffle" } else { "role" },
                    glyph,
                    17.,
                    color,
                ))
                .child(txt(NAMES[i], 14., color));
            if active {
                button = button.bg(rgb(c.soft));
            }
            picker = picker.child(button);
        }
        picker
    }
    fn hero_card(&self, t: f32, h: f32, cx: &mut Context<Self>) -> Div {
        let c = self.board_colors();
        let rolling = t < 800.;
        let phase = (t / 800.).clamp(0., 1.);
        // Slow the reel down near the reveal. Keep both columns fixed, even for long IDs.
        let pool = if rolling {
            rules::champions(POS[self.ui.position], "")
        } else {
            vec![]
        };
        let step = 12. * (1. - (1. - phase).powi(2));
        let hero = if !pool.is_empty() && phase < 0.78 {
            let seed = self.ui.champion["id"]
                .as_str()
                .unwrap_or_default()
                .bytes()
                .fold(0usize, |a, b| a + b as usize);
            pool[(seed + step as usize) % pool.len()]
        } else {
            &self.ui.champion
        };
        let slide = if phase < 0.78 {
            step.fract()
        } else {
            ((phase - 0.78) / 0.22).clamp(0., 1.)
        };
        let reveal = 1. - (1. - slide).powi(3);
        let mut face = row()
            .size(px(104.))
            .rounded(px(24.))
            .bg(rgb(c.soft))
            .justify_center()
            .overflow_hidden();
        if let Some(src) = self.ui.portrait.as_ref().filter(|_| !rolling) {
            face = face.child(
                img(src.clone())
                    .size_full()
                    .with_fallback(|| ico("die", 60., 0xf4b321).into_any_element()),
            );
        } else {
            face = face.child(ico(
                "die",
                60. - 4. * (phase * std::f32::consts::PI).sin(),
                c.gold,
            ));
        }
        let name = hero["name"].as_str().unwrap_or("這場玩誰？");
        let label = hero["id"]
            .as_str()
            .unwrap_or("從目前英雄池隨機選出一位英雄。");
        col().gap(px(18.)).child(self.position_picker(cx)).child(
            c.workspace()
                .h(px(h - 58.))
                .justify_center()
                .gap(px(28.))
                .child(face)
                .child(
                    col()
                        .w(px(294.))
                        .flex_none()
                        .gap(px(5.))
                        .relative()
                        .top(px(9. * (1. - reveal)))
                        .opacity(0.47 + 0.53 * reveal)
                        .child(
                            txt(
                                name.to_owned(),
                                if name.chars().count() > 9 { 26. } else { 32. },
                                c.ink,
                            )
                            .h(px(48.))
                            .truncate()
                            .font_weight(FontWeight::BOLD),
                        )
                        .child(txt(label.to_owned(), 15., c.muted).h(px(24.)).truncate()),
                ),
        )
    }
}
impl Board {
    fn role_cards(
        &self,
        t: f32,
        h: f32,
        narrow: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = self.board_colors();
        let b = self.current_board();
        let players = list(&b["players"]);
        let room = self.room_active();
        if players.is_empty() {
            let (title, description, button, action) = if room {
                (
                    "等待隊長核准",
                    "核准後會顯示隊伍，下次同隊時自動配對。",
                    "取消申請",
                    if self.room["groupMode"] == true {
                        "rooms:withdraw"
                    } else {
                        "rooms:leave"
                    },
                )
            } else if self.using_lobby() {
                (
                    "等待 LoL 大廳",
                    "進入大廳後會自動載入隊伍，也可以改用手動名單。",
                    "重新讀取",
                    "lobby:refresh",
                )
            } else {
                (
                    "這場誰一起玩？",
                    "加入 1～5 位玩家，再為隊友指定主位或交給抽籤。",
                    "加入玩家",
                    "ui:roster",
                )
            };
            let hand = self.waiting_hand(h, w);
            return c
                .workspace()
                .h(px(h))
                .child(div().flex().w_1_2().justify_center().child(hand))
                .child(
                    col()
                        .flex_1()
                        .min_w(px(0.))
                        .pr(px(24.))
                        .items_start()
                        .gap(px(12.))
                        .child(txt(title, 22., c.ink).font_weight(FontWeight::BOLD))
                        .child(txt(description, 14., c.muted))
                        .child(
                            self.pill(action, cx)
                                .mt(px(6.))
                                .bg(rgb(c.soft))
                                .child(self.action_icon(
                                    action,
                                    if room || self.using_lobby() {
                                        "users"
                                    } else {
                                        "plus"
                                    },
                                    17.,
                                    c.gold,
                                ))
                                .child(txt(button, 15., c.gold).font_weight(FontWeight::BOLD)),
                        ),
                );
        }
        let rows = results(b);
        let labels = rules::labels(&b["players"]);
        let mut sorted: Vec<_> = players
            .iter()
            .enumerate()
            .map(|(i, p)| (i, p, rows.iter().find(|r| r["name"] == p["name"])))
            .collect();
        sorted.sort_by_key(|(_, _, r)| r.map(order).unwrap_or(5));
        let mut cards = row().w_full().gap(px(if narrow { 9. } else { 15. }));
        for (i, (idx, p, r)) in sorted.into_iter().enumerate() {
            let own_id = if room {
                &self.room["memberId"]
            } else {
                &b["team"]["own"]["id"]
            };
            let own = !own_id.is_null() && *own_id == p["id"];
            let n = text(&p["name"]);
            let lock = text(&b["preferences"][n]);
            let phase = ((t - 85. * i as f32) / 460.).clamp(0., 1.);
            let rolling = t < 800.;
            let show = r.is_some() && phase > 0.63;
            let color = if own { c.gold } else { c.muted };
            // Each card gently lifts, swaps at the dimmest point and settles.
            let visibility = if rolling {
                ((phase - 0.63).abs() / 0.32).min(1.)
            } else {
                1.
            };
            let role = if show {
                text(&r.unwrap()["main"])
            } else if rolling {
                ""
            } else {
                lock
            };
            let secondary = if show {
                text(&r.unwrap()["secondary"])
            } else {
                ""
            };
            let hover_key = format!("seat-{idx}");
            let glyph = ROLES
                .iter()
                .position(|&v| v == role)
                .map(lane_glyph)
                .unwrap_or_else(|| art::icon("die"));
            let request = (room && self.room_host() && self.room["connection"] == "connected")
                .then(|| {
                    list(&self.room["room"]["pendingMembers"])
                        .iter()
                        .find(|m| m["name"] == p["name"])
                })
                .flatten();
            let editable = request.is_none() && self.can_edit(idx);
            let caption = if !role.is_empty() {
                role
            } else if rolling {
                "抽籤中"
            } else {
                ""
            };
            let mid = if rolling {
                (phase * std::f32::consts::PI).sin()
            } else {
                0.
            };
            let compact = h < 292. || narrow;
            let dia = if room && compact {
                56.
            } else if compact {
                74.
            } else {
                94.
            };
            let mut name = row()
                .max_w_full()
                .px(px(10.))
                .justify_center()
                .gap(px(6.))
                .child(
                    txt(
                        text(&labels[n]).to_owned(),
                        if narrow { 15. } else { 17. },
                        c.ink,
                    )
                    .truncate()
                    .font_weight(FontWeight::BOLD),
                );
            if room && p["id"].is_string() && p["id"] == self.room["room"]["hostId"] {
                name = name.child(self.captain_badge());
            }
            if own {
                name = name.child(txt("你", 13., c.gold).flex_none());
            }
            let mut header = col().items_center().max_w_full().gap(px(4.)).child(name);
            if room && request.is_none() {
                let state = self.player_state(p);
                let tint = match state {
                    "在線" | "已套用" => {
                        if self.dark {
                            0x88e5b4
                        } else {
                            0x116845
                        }
                    }
                    "套用失敗" => {
                        if self.dark {
                            0xff9994
                        } else {
                            0xaf3932
                        }
                    }
                    _ => c.muted,
                };
                let status = row()
                    .gap(px(5.))
                    .child(div().size(px(6.)).rounded_full().bg(rgb(tint)))
                    .child(txt(state, 12., tint));
                header = header.child(status);
            }
            if !room
                && own
                && self.using_lobby()
                && self.lobby_attention()
                && self.lobby_status() != "確認新隊伍"
            {
                header = header.child(txt(self.lobby_status(), 13., c.muted));
            }
            let specified = if show && room {
                self.room["room"]["result"]
                    .get("preferences")
                    .map_or(lock, |v| text(&v[n]))
            } else {
                lock
            };
            let face = row()
                .relative()
                .when(!role.is_empty() && role == specified, |face| {
                    face.child(
                        row()
                            .absolute()
                            .top(px(-6.))
                            .right(px(-6.))
                            .size(px(26.))
                            .justify_center()
                            .rounded_full()
                            .bg(rgb(0xf8bc38))
                            .child(self.action_icon(
                                &format!("ui:lock:{role}"),
                                "lock",
                                15.,
                                0x382809,
                            )),
                    )
                })
                .justify_center()
                .size(px(dia))
                .rounded(px(24.))
                .border_1()
                .border_color(rgb(if own { 0xc39638 } else { c.line }))
                .child(
                    self.moving_glyph(
                        &hover_key,
                        if role.is_empty() { "die" } else { "seat-role" },
                        glyph,
                        dia * 0.58,
                        color,
                    )
                    .opacity(0.15 + 0.85 * visibility),
                );
            let center = col()
                .items_center()
                .gap(px(if compact { 4. } else { 9. }))
                .child(div().h(px(dia + 12.)).pt(px(12. - 7. * mid)).child(face))
                .child(
                    txt(
                        caption,
                        if show { 20. } else { 16. },
                        if show { c.ink } else { color },
                    )
                    .h(px(if caption.is_empty() { 0. } else { 30. }))
                    .opacity(visibility)
                    .font_weight(FontWeight::BOLD),
                );
            let sub_size = if compact { 19. } else { 24. };
            let sub = row()
                .justify_center()
                .gap(px(5.))
                .h(px(if caption.is_empty() { 0. } else { sub_size }))
                .opacity(visibility);
            let center = center.child(
                if let Some(index) = ROLES.iter().position(|&v| v == secondary) {
                    sub.child(txt("副位", 12., c.muted))
                        .child(self.moving_glyph(
                            &hover_key,
                            "seat-secondary",
                            lane_glyph(index),
                            sub_size,
                            color,
                        ))
                        .child(txt(secondary, 15., c.ink).font_weight(FontWeight::SEMIBOLD))
                } else {
                    sub
                },
            );
            let mut footer = row().gap(px(5.)).h(px(20.));
            let mut card = col()
                .id(("seat", idx))
                .group("player-seat")
                .when(!rolling && request.is_none(), |card| {
                    card.on_hover(self.preview_hover(hover_key, cx))
                })
                .flex_1()
                .min_w(px(0.))
                .h(px(h))
                .items_center()
                .justify_between()
                .py(px(if compact && room {
                    8.
                } else if compact {
                    15.
                } else {
                    24.
                }))
                .rounded(px(22.))
                .border_1()
                .border_color(rgb(if own { c.soft } else { c.line }))
                .when(!self.dark, |s| s.shadow_sm())
                .bg(rgb(if own { c.soft } else { c.paper }));
            if editable && !rolling {
                card = card
                    .cursor_pointer()
                    .hover(move |s| s.border_color(rgb(c.muted)))
                    .on_click(
                        cx.listener(move |s, _, w, cx| s.act(&format!("ui:pick:{idx}"), w, cx)),
                    );
                footer = footer
                    .child(txt(
                        if lock.is_empty() {
                            if show {
                                "下輪隨機"
                            } else {
                                "主位　隨機"
                            }
                            .to_owned()
                        } else if show {
                            format!("下輪指定{lock}")
                        } else {
                            format!("主位　{lock}")
                        },
                        13.,
                        color,
                    ))
                    .child(ico("chevron", 13., color));
            } else if !lock.is_empty() {
                footer = footer.child(ico("lock", 13., color)).child(txt(
                    format!("主位　{lock}"),
                    13.,
                    color,
                ));
            }
            let mut center = center;
            if let Some(m) = request {
                let id = text(&m["id"]);
                center = col()
                    .items_center()
                    .gap_2()
                    .child(ico("users", 26., c.gold))
                    .child(
                        txt(
                            if m["connected"] == true {
                                "申請加入"
                            } else {
                                "申請者離線"
                            },
                            15.,
                            c.ink,
                        )
                        .font_weight(FontWeight::SEMIBOLD),
                    );
                if m["connected"] == true {
                    center = center.child(self.btn("核准", format!("rooms:approve:{id}"), cx));
                    if self.room["groupMode"] == true && self.room["trustAvailable"] == true {
                        center = center.child(txt("下次同隊自動配對", 12., c.muted));
                    }
                }
                footer = row().child(self.btn("拒絕", format!("rooms:remove:{id}"), cx));
            }
            let mut body = card
                .child(header.when(room, |el| el.h(px(48.))))
                .child(center);
            let mut actions = row().gap(px(3.)).h(px(27.)).when(!own, |el| {
                el.opacity(0.55)
                    .group_hover("player-seat", |style| style.opacity(1.))
            });
            if room
                && request.is_none()
                && !own
                && p["manual"] != true
                && self.room["connection"] == "connected"
                && !rolling
            {
                let id = text(&p["id"]);
                let online = p["connected"] == true;

                for (op, label, allowed) in [
                    (
                        "transfer",
                        "轉交抽籤隊長",
                        self.room_host() && online && self.room["groupMode"] == true,
                    ),
                    ("remove", "移出同步", self.room_host()),
                ] {
                    if !allowed {
                        continue;
                    }

                    let action = format!("rooms:{op}:{id}");
                    let icon = match op {
                        "transfer" => "transfer",
                        _ => "close",
                    };
                    let hint = action.clone();
                    let board = cx.entity().downgrade();
                    let mut tool = row()
                        .id(SharedString::from(action.clone()))
                        .relative()
                        .size(px(28.))
                        .rounded(px(7.))
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |el| el.bg(rgb(c.hover)))
                        .on_hover(move |over, _, cx| {
                            let _ = board.update(cx, |b, cx| {
                                if *over {
                                    b.ui.player_hint = Some((hint.clone(), label));
                                    if b.motion && !cx.reduce_motion() {
                                        b.ui.icons.start(&hint);
                                    }
                                } else if b
                                    .ui
                                    .player_hint
                                    .as_ref()
                                    .is_some_and(|(key, _)| key == &hint)
                                {
                                    b.ui.player_hint = None;
                                }
                                cx.notify();
                            });
                        })
                        .child(self.action_icon(&action, icon, 16., c.muted));
                    if self
                        .ui
                        .player_hint
                        .as_ref()
                        .is_some_and(|(key, _)| key == &action)
                    {
                        tool = tool.child(deferred(
                            txt(label, 12., c.paper)
                                .absolute()
                                .bottom(px(31.))
                                .w(px(92.))
                                .text_center()
                                .py_1()
                                .bg(rgb(c.ink))
                                .rounded(px(6.)),
                        ));
                    }
                    actions = actions.child(tool.on_click(cx.listener(move |s, _, w, cx| {
                        cx.stop_propagation();
                        s.act(&action, w, cx)
                    })));
                }
            }
            if room
                && !own
                && p["id"] == self.room["room"]["hostId"]
                && p["connected"] == true
                && self.room["groupMode"] == true
                && self.room["groupVerified"] != true
                && self.room["confirmCaptain"] == true
                && list(&self.room["pairableMemberIds"]).contains(&p["id"])
            {
                let key = format!("rooms:trust:{}", text(&p["id"]));
                actions = actions.child(self.btn("確認隊長裝置", key, cx));
            }
            if own
                && ((room && self.retry_report())
                    || (!room
                        && self.using_lobby()
                        && self.lobby_status() == "套用失敗"
                        && self.prefs["autoApplyRoles"] == true))
            {
                let (key, label) = if room {
                    ("rooms:retry", "重送狀態")
                } else {
                    ("lobby:retry", "重試套用")
                };
                actions = actions.child(
                    txt(label, 13., c.gold)
                        .id(key)
                        .cursor_pointer()
                        .px_2()
                        .on_click(cx.listener(move |b, _, w, cx| {
                            cx.stop_propagation();
                            b.act(key, w, cx)
                        })),
                );
            }
            if (room && request.is_none())
                || (own && self.using_lobby() && self.lobby_status() == "套用失敗")
            {
                body = body.child(actions);
            }
            let mut slot = div()
                .relative()
                .flex()
                .flex_1()
                .min_w(px(0.))
                .child(body.child(footer));
            if self.panel == "ui:role"
                && self
                    .ui
                    .role
                    .as_ref()
                    .is_some_and(|(seat, _, _)| *seat == idx)
            {
                let menu = self.role_menu(cx);
                let placement = div().absolute().bottom(px(43.)).w(px(208.));
                let placement = if i == players.len() - 1 && i > 0 {
                    placement.right_0()
                } else {
                    placement.left_0()
                };
                slot = slot.child(deferred(placement.child(self.enter(menu, "role-menu"))));
            }
            cards = cards.child(slot);
        }
        cards
    }

    pub(crate) fn render_board(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let c = self.board_colors();
        let bold = FontWeight::BOLD;
        let t = self.ui.tick(self.motion && !cx.reduce_motion());
        let rolling = t < 800.;
        if rolling {
            w.request_animation_frame();
        } else {
            self.ui.spin = None;
        }
        let narrow = f32::from(w.viewport_size().width) < 974.;
        let margin = if narrow { 20. } else { 40. };
        let h = (f32::from(w.viewport_size().height) - 392.).clamp(240., 370.);
        let room = self.room_active();
        let hero = self.hero;
        if hero
            || !self.motion
            || cx.reduce_motion()
            || !self.panel.is_empty()
            || !list(&self.current_board()["players"]).is_empty()
        {
            self.ui.fan = Default::default();
        }
        let board = self.current_board();
        let count = list(&board["players"]).len();
        let done = if hero {
            !self.ui.champion.is_null()
        } else {
            !results(board).is_empty()
        };
        let mut header = row()
            .w_full()
            .h(px(TOOLBAR_HEIGHT))
            .flex_none()
            .gap(px(if narrow { 6. } else { 10. }))
            .pr(px(morgan_ui::BUTTONS_WIDTH + 20. - margin))
            .child(
                row()
                    .id("window-brand")
                    .h_full()
                    .window_control_area(WindowControlArea::Drag)
                    .child(ico("die", 26., 0xf8b919))
                    .child(
                        txt("英雄聯盟抽籤工具", 15., c.ink)
                            .font_weight(bold)
                            .ml(px(10.))
                            .mr(px(if narrow { 18. } else { 26. })),
                    ),
            );
        for (name, action, active) in [("抽分路", "ui:roles", !hero), ("抽英雄", "ui:heroes", hero)]
        {
            let mut tab = self.pill(action, cx).px(px(if narrow { 13. } else { 16. }));
            if active {
                tab = tab.bg(rgb(c.paper));
            }
            header = header.child(tab.child(
                txt(name, 15., if active { c.ink } else { c.muted }).font_weight(if active {
                    bold
                } else {
                    FontWeight::NORMAL
                }),
            ));
        }
        header = header
            .child(
                div()
                    .id("window-drag")
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                self.pill("stats", cx)
                    .child(self.action_icon("stats", "stats", 17., c.muted))
                    .when(f32::from(w.viewport_size().width) > 850., |el| {
                        el.child(txt("歷史統計", 14., c.muted))
                    }),
            )
            .child(self.pill("theme", cx).child(self.action_icon(
                "theme",
                if self.dark { "sun" } else { "moon" },
                19.,
                c.muted,
            )))
            .child(
                self.pill("settings", cx)
                    .relative()
                    .child(self.action_icon("settings", "settings", 20., c.muted))
                    .when(self.updates.offer().is_some(), |pill| {
                        pill.child(
                            div()
                                .absolute()
                                .top(px(4.))
                                .right(px(5.))
                                .size(px(9.))
                                .rounded_full()
                                .bg(rgb(if self.dark { 0x77dfb0 } else { 0x108453 })),
                        )
                    }),
            );
        let title = if hero {
            "抽英雄"
        } else if done {
            "本次分路"
        } else if room || self.using_lobby() || (self.following() && count == 0) {
            "分路抽籤"
        } else {
            "手動抽籤"
        };
        let meta = if hero {
            txt(
                format!(
                    "{}　·　{} 位英雄",
                    NAMES[self.ui.position],
                    rules::champions(POS[self.ui.position], "").len()
                ),
                14.,
                c.muted,
            )
        } else {
            self.source_line(count, cx)
        };
        let mut heading = row()
            .w_full()
            .mb(px(26.))
            .gap(px(8.))
            .child(
                col()
                    .gap(px(4.))
                    .child(txt(title, 25., c.ink).font_weight(bold))
                    .child(meta),
            )
            .child(div().flex_1());
        if hero {
            heading = heading.child(
                self.pill("ui:pool", cx)
                    .border_1()
                    .border_color(rgb(c.line))
                    .child(self.action_icon("ui:pool", "pool", 16., c.ink))
                    .child(txt("英雄池一覽", 14., c.ink)),
            );
        } else if !room && !self.sync_interrupted() {
            if !self.using_lobby() && count > 0 {
                heading = heading.child(
                    self.pill("ui:roster", cx)
                        .child(self.action_icon("ui:roster", "users", 16., c.muted))
                        .child(txt("編輯名單", 14., c.muted)),
                );
            }
        }
        let cards = if hero {
            self.hero_card(t, h, cx)
        } else {
            self.role_cards(t, h, narrow, w, cx)
        };
        let mut bar = row().w_full().min_h(px(44.)).mt(px(27.)).gap(px(10.));
        if !hero && (!room || self.room_host()) {
            bar = bar.child(self.discord_bar(cx));
        }
        bar = bar.child(div().flex_1());
        if done && !rolling {
            let copied = self
                .ui
                .copied
                .as_ref()
                .is_some_and(|s| s == &self.copy_text());
            bar = bar.child(
                self.pill("ui:copy", cx)
                    .border_1()
                    .border_color(rgb(c.line))
                    .child(
                        txt(if copied { "已複製" } else { "複製結果" }, 14., c.ink)
                            .w(px(58.))
                            .text_center(),
                    )
                    .child(self.action_icon(
                        "ui:copy",
                        if copied { "check" } else { "copy" },
                        16.,
                        c.ink,
                    )),
            );
        }
        let locked = !hero && !room && self.solo_locked();
        let caption = if rolling {
            "抽籤中…"
        } else if hero {
            if done {
                "重新抽一隻"
            } else {
                "開始抽英雄"
            }
        } else if self.sync_interrupted() {
            "查看連線"
        } else if room && self.team_changed() {
            "確認新隊伍"
        } else if locked && self.using_lobby() {
            "請確認大廳"
        } else if locked {
            "處理中…"
        } else if count == 0 && !room {
            if self.using_lobby() {
                "查看大廳"
            } else {
                "加入玩家"
            }
        } else if done {
            "重新抽籤"
        } else {
            "開始抽籤"
        };
        let icon = if !hero && self.sync_interrupted() {
            "refresh"
        } else if !hero && !room && count == 0 {
            "users"
        } else {
            "shuffle"
        };
        if !hero
            && room
            && self.room_host()
            && !list(&self.room["room"]["pendingMembers"]).is_empty()
            && !self.sync_interrupted()
        {
            bar = bar.child(
                col()
                    .child(txt(format!("本輪抽 {count} 人"), 14., c.ink))
                    .child(txt("待核准的玩家收不到結果", 12., c.muted)),
            );
        }
        if !hero && count == 0 && !self.sync_interrupted() {
            // The empty workspace already owns the only add / cancel button.
        } else if room && !hero && !self.room_host() && !self.sync_interrupted() {
            bar = bar.child(txt(
                if self.room["room"]["pendingApproval"] == true {
                    "等待隊長核准"
                } else if done {
                    "已同步抽籤結果"
                } else {
                    "等待隊長抽籤"
                },
                15.,
                c.muted,
            ));
        } else {
            bar = bar.child(
                self.pill(
                    if !hero && room && self.team_changed() && !self.sync_interrupted() {
                        "review"
                    } else if locked && self.using_lobby() && !rolling && !self.sync_interrupted() {
                        "lobby"
                    } else {
                        "ui:draw"
                    },
                    cx,
                )
                .w(px(146.))
                .h(px(44.))
                .bg(rgb(if rolling { c.muted } else { c.ink }))
                .hover(move |s| s.bg(rgb(c.muted)))
                .child(self.action_icon("ui:draw", icon, 19., c.paper))
                .child(txt(caption, 16., c.paper).font_weight(bold)),
            );
        }
        if !hero && self.sync_interrupted() {
            bar = bar.relative().child(
                txt("同步中斷，恢復連線後才能抽籤", 13., c.gold)
                    .absolute()
                    .right_0()
                    .top(px(51.)),
            );
        } else if caption == "重新抽籤" {
            let destination = crate::webhooks::active(&self.data["discord"])
                .filter(|_| self.bg["offline"] != true && !self.discord_pending());
            let note = destination.map_or_else(
                || "重抽會計入統計".to_owned(),
                |name| format!("重抽會計入統計，並傳送到「{name}」"),
            );
            bar = bar.relative().child(
                txt(
                    note,
                    13.,
                    if destination.is_some() {
                        if self.dark {
                            0x88e5b4
                        } else {
                            0x116845
                        }
                    } else {
                        c.muted
                    },
                )
                .absolute()
                .right_0()
                .top(px(51.))
                .max_w(px(430.))
                .truncate(),
            );
        }
        let footer = if self.bg["offline"] == true {
            "離線模式　·　已暫停外部操作"
        } else if hero {
            "英雄抽籤不計入統計，也不傳送至 Discord"
        } else {
            if room && !self.room_host() {
                ""
            } else if done {
                "重抽沿用指定主位，變更指定會清除本輪結果"
            } else if count > 0 {
                "點玩家卡片指定主位，其餘隨機"
            } else {
                ""
            }
        };
        col()
            .relative()
            .size_full()
            .font_family(morgan_ui::FONT)
            .bg(rgb(c.bg))
            .text_color(rgb(c.ink))
            .px(px(margin))
            .pb(px(16.))
            .child(header)
            .child(div().flex_1())
            .child(heading)
            .child(
                self.enter(
                    div().child(
                        cards
                            .id("current-workspace")
                            .when(!hero && count == 0, |el| el.on_hover(self.fan_hover(cx))),
                    ),
                    if hero { "hero-content" } else { "role-content" },
                ),
            )
            .child(bar)
            .child(div().flex_1())
            .child(txt(footer, 12., c.muted).min_h(px(18.)).text_center())
    }
}

#[cfg(test)]
mod tests {
    use super::{format_copy, owner, results};
    use serde_json::json;
    #[::core::prelude::v1::test]
    fn copy_is_lane_sorted_unique_and_does_not_include_private_tags() {
        let b = json!({"result":[{"name":"小米#TW1","main":"打野","secondary":"中路"},{"name":"小米#TW2","main":"上路"}]});
        assert_eq!(
            format_copy(results(&b)),
            "### 英雄聯盟分路結果\n> **小米 · 2**　上路\n> **小米 · 1**　打野／中路"
        );
        assert_eq!(format_copy(&[]), "");
    }
    #[::core::prelude::v1::test]
    fn picker_reserves_other_players_lanes() {
        let b = json!({"players":[{"name":"甲"},{"name":"乙"}],"preferences":{"甲":"打野"}});
        assert_eq!(owner(&b, 0, "打野"), None);
        assert_eq!(owner(&b, 1, "打野"), Some("甲"));
        assert_eq!(owner(&b, 1, ""), None);
    }
}
