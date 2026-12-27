#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
use gpui_kit::{
    component::input::{AnyInputState, InputState, TextareaState},
    prelude::*,
    *,
};
use morgan_ui::{self as ui, col, ico, motion::Icons, row, txt, Button, ThemeColors as Colors};

const TABS: [&str; 4] = ["圖示動態", "按鈕與輸入", "選單與回饋", "色彩與數據"];
const GLYPHS: [(&str, &str); 24] = [
    ("settings", "設定"),
    ("plus", "新增"),
    ("shuffle", "隨機"),
    ("stats", "統計"),
    ("copy", "複製"),
    ("refresh", "重新讀取"),
    ("users", "成員"),
    ("pool", "選擇範圍"),
    ("sun", "日間"),
    ("moon", "夜間"),
    ("die", "骰子"),
    ("shield", "驗證"),
    ("discord", "Discord"),
    ("send", "傳送"),
    ("chevron", "展開"),
    ("check", "完成"),
    ("close", "關閉"),
    ("lock", "鎖定"),
    ("crown", "隊長"),
    ("pause", "暫停"),
    ("tray", "系統匣"),
    ("download", "下載"),
    ("warning", "提醒"),
    ("error", "錯誤"),
];
struct Gallery {
    dark: bool,
    tab: usize,
    icons: Icons,
    fields: Vec<AnyInputState>,
    sort: Entity<ui::DropdownState>,
    checked: bool,
    dialog: bool,
    notice: &'static str,
}
fn heading(s: &'static str, c: Colors) -> Div {
    txt(s, 16., c.ink).font_weight(FontWeight::SEMIBOLD)
}
impl Gallery {
    fn hover(
        cx: &Context<Self>,
        id: &'static str,
        icon: &'static str,
    ) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let entity = cx.entity().downgrade();
        move |inside, _, cx| {
            if *inside && !cx.reduce_motion() {
                let _ = entity.update(cx, |g, cx| {
                    if g.icons.start(id, icon) {
                        cx.notify()
                    }
                });
            }
        }
    }

    fn grid(&self, c: Colors, cx: &mut Context<Self>) -> Div {
        let mut grid = col().gap(px(10.));
        for line in GLYPHS.chunks(6) {
            let mut r = row().gap(px(10.));
            for &(name, label) in line {
                let animated = matches!(
                    name,
                    "settings"
                        | "plus"
                        | "shuffle"
                        | "stats"
                        | "copy"
                        | "refresh"
                        | "users"
                        | "pool"
                        | "sun"
                        | "moon"
                        | "die"
                        | "shield"
                        | "send"
                        | "chevron"
                );
                let tile = col()
                    .id(name)
                    .h(px(100.))
                    .flex_1()
                    .rounded(px(14.))
                    .items_center()
                    .justify_center()
                    .bg(rgb(c.paper))
                    .gap(px(10.))
                    .hover(move |s| s.bg(rgb(c.hover)))
                    .when(animated, |s| {
                        s.cursor_pointer()
                            .on_hover(Self::hover(cx, name, name))
                            .on_click(cx.listener(move |g, _, _, cx| {
                                if !cx.reduce_motion() && g.icons.start(name, name) {
                                    cx.notify()
                                }
                            }))
                    })
                    .child(self.icons.icon(name, name, 26., c.ink))
                    .child(txt(label, 13., c.muted));
                r = r.child(tile);
            }
            grid = grid.child(r)
        }
        grid.child(
            row()
                .gap(px(10.))
                .child(ico("github", 16., c.muted))
                .child(txt("GitHub", 13., c.muted))
                .child(ico("transfer", 16., c.muted))
                .child(txt("移轉", 13., c.muted))
                .child(div().flex_1())
                .child(txt(
                    "滑過圖示預覽動態　·　Discord 與狀態圖示保持靜止",
                    13.,
                    c.muted,
                )),
        )
    }
    fn forms(&self, c: Colors, cx: &mut Context<Self>) -> Div {
        let mut examples = row().gap(px(10.));
        for (i, (label, style)) in [
            ("主要操作", Button::Primary),
            ("次要操作", Button::Secondary),
            ("略過", Button::Quiet),
            ("移除", Button::Danger),
        ]
        .into_iter()
        .enumerate()
        {
            examples = examples.child(c.button(format!("action-{i}"), label, style).on_click(
                cx.listener(move |g, _, _, cx| {
                    g.notice = label;
                    cx.notify();
                }),
            ))
        }
        let weak = cx.entity().downgrade();
        let left = c
            .card()
            .flex_1()
            .child(heading("操作層級", c))
            .child(examples)
            .child(c.rule())
            .child(heading("膠囊按鈕", c))
            .child(
                row()
                    .gap(px(8.))
                    .child(
                        c.pill("pill")
                            .bg(rgb(c.soft))
                            .on_hover(Self::hover(cx, "add", "plus"))
                            .child(self.icons.icon("add", "plus", 17., c.gold))
                            .child(txt("新增項目", 14., c.gold))
                            .on_click(cx.listener(|g, _, _, cx| {
                                g.notice = "新增項目";
                                cx.notify()
                            })),
                    )
                    .child(
                        c.pill("icon")
                            .on_hover(Self::hover(cx, "gear", "settings"))
                            .child(self.icons.icon("gear", "settings", 20., c.muted))
                            .on_click(cx.listener(|g, _, _, cx| {
                                g.notice = "";
                                g.dialog = true;
                                cx.notify()
                            })),
                    ),
            )
            .child(c.rule())
            .child(heading("開關", c))
            .child(c.switch_row(
                "示範通知",
                self.checked,
                "demo-switch",
                move |v, _, cx| {
                    let _ = weak.update(cx, |g, cx| {
                        g.checked = *v;
                        cx.notify();
                    });
                },
            ))
            .child(txt(
                if self.checked {
                    "已開啟"
                } else {
                    "已關閉"
                },
                14.,
                c.muted,
            ));
        let mut right = c.card().flex_1().child(heading("輸入欄位", c));
        for (i, label) in ["單行文字", "遮罩欄位", "多行文字"].iter().enumerate() {
            right = right
                .child(c.section(label))
                .child(ui::input(&self.fields[i]));
        }
        row().items_start().gap(px(16.)).child(left).child(right)
    }
    fn menus(&self, c: Colors, cx: &mut Context<Self>) -> Div {
        let mut menu = c.menu_surface();
        for (id, title, icon) in [
            ("detail", "檢視詳細資料", "stats"),
            ("access", "權限說明", "shield"),
            ("prefs", "偏好設定", "settings"),
        ] {
            menu = menu.child(
                c.nav(id, title, self.icons.icon(id, icon, 17., c.muted))
                    .on_hover(Self::hover(cx, id, icon))
                    .on_click(cx.listener(move |g, _, _, cx| {
                        g.notice = title;
                        g.dialog = true;
                        cx.notify()
                    })),
            )
        }
        let left = col()
            .flex_1()
            .gap(px(18.))
            .child(heading("下拉選單", c))
            .child(ui::dropdown(&self.sort, "排序方式"))
            .child(heading("浮動選單", c))
            .child(menu)
            .child(c.section("短暫訊息"))
            .child(row().child(c.toast("已複製到剪貼簿（示意）")));
        let mut right = c.card().flex_1().child(heading("狀態與提示", c));
        for (icon, title, detail) in [
            ("check", "已完成", "用靜止的勾號確認操作結果"),
            ("pause", "已停用", "保持低調，不使用警示色"),
            ("warning", "需要確認", "提供下一步的操作說明"),
            ("error", "無法完成", "說明原因，保留重試入口"),
        ] {
            let color = match icon {
                "error" => {
                    if c.dark {
                        0xff9994
                    } else {
                        0xaf3932
                    }
                }
                "warning" => c.gold,
                "check" => {
                    if c.dark {
                        0x9fdfba
                    } else {
                        ui::SUCCESS
                    }
                }
                _ => c.muted,
            };
            right = right.child(
                row().gap(px(14.)).child(ico(icon, 19., color)).child(
                    col()
                        .child(txt(title, 15., color))
                        .child(txt(detail, 13., c.muted)),
                ),
            );
        }
        row().items_start().gap(px(28.)).child(left).child(
            right.child(c.rule()).child(
                row().child(
                    c.button("open", "開啟對話框", Button::Primary)
                        .on_click(cx.listener(|g, _, _, cx| {
                            g.notice = "";
                            g.dialog = true;
                            cx.notify()
                        })),
                ),
            ),
        )
    }
    fn data(&self, c: Colors, cx: &mut Context<Self>) -> Div {
        let mut palette = c.card().flex_1().child(heading("介面色彩", c));
        for (name, value) in [
            ("背景", c.bg),
            ("表面", c.paper),
            ("主要文字", c.ink),
            ("輔助文字", c.muted),
            ("分隔線", c.line),
            ("懸停", c.hover),
            ("重點底色", c.soft),
            ("重點文字", c.gold),
        ] {
            palette = palette.child(
                row()
                    .gap(px(14.))
                    .child(
                        div()
                            .size(px(24.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(rgb(c.line))
                            .bg(rgb(value)),
                    )
                    .child(c.label(name))
                    .child(div().flex_1())
                    .child(txt(format!("#{value:06X}"), 13., c.muted)),
            );
        }
        let mut chart = c.card().flex_1().child(heading("統計分布", c)).child(txt(
            "使用示範資料，依序展開各列",
            13.,
            c.muted,
        ));
        for (i, (name, v)) in [
            ("設計", 42),
            ("開發", 26),
            ("測試", 18),
            ("文件", 9),
            ("維護", 5),
        ]
        .into_iter()
        .enumerate()
        {
            chart = chart.child(
                row()
                    .h(px(32.))
                    .gap(px(14.))
                    .child(c.label(name))
                    .child(c.meter(
                        format!("sample-{i}"),
                        v as f32 / 100.,
                        c.chart_color(i == 0),
                        i,
                        !cx.reduce_motion(),
                    ))
                    .child(txt(format!("{v}%"), 14., c.muted).w(px(38.)).text_right()),
            )
        }
        row().items_start().gap(px(16.)).child(palette).child(
            chart
                .child(c.rule())
                .child(c.section("文字層級"))
                .child(txt("區段標題", 22., c.ink).font_weight(FontWeight::BOLD))
                .child(c.label("一般內文"))
                .child(txt("補充說明", 13., c.muted)),
        )
    }
}

impl Render for Gallery {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = Colors::new(self.dark);
        if self.icons.tick(!cx.reduce_motion()) {
            w.request_animation_frame()
        }
        let mut bar = row()
            .h(px(ui::HEADER_HEIGHT))
            .flex_none()
            .gap(px(4.))
            .pl(px(26.))
            .pr(px(ui::BUTTONS_WIDTH + 12.))
            .child(
                row()
                    .id("brand")
                    .window_control_area(WindowControlArea::Drag)
                    .h_full()
                    .gap(px(10.))
                    .child(ico("pool", 19., c.gold))
                    .child(heading("Morgan UI", c))
                    .child(div().w(px(12.))),
            );
        for (i, title) in TABS.iter().enumerate() {
            bar = bar.child(
                c.pill(format!("tab-{i}"))
                    .when(i == self.tab, |s| s.bg(rgb(c.paper)))
                    .child(txt(
                        *title,
                        14.,
                        if i == self.tab { c.ink } else { c.muted },
                    ))
                    .on_click(cx.listener(move |g, _, _, cx| {
                        g.tab = i;
                        g.notice = "";
                        cx.notify()
                    })),
            )
        }
        bar = bar
            .child(
                div()
                    .id("drag")
                    .window_control_area(WindowControlArea::Drag)
                    .flex_1()
                    .h_full(),
            )
            .child(
                c.pill("theme")
                    .on_hover(Self::hover(
                        cx,
                        "mode",
                        if self.dark { "sun" } else { "moon" },
                    ))
                    .child(self.icons.icon(
                        "mode",
                        if self.dark { "sun" } else { "moon" },
                        19.,
                        c.muted,
                    ))
                    .on_click(cx.listener(|g, _, _, cx| {
                        g.dark = !g.dark;
                        Colors::new(g.dark).sync_theme(cx);
                        cx.notify()
                    })),
            );
        let (intro, body) = match self.tab {
            0 => (
                "滑過或點一下圖示，觀察起點、軌跡與停下的位置。",
                self.grid(c, cx),
            ),
            1 => (
                "試按不同層級的操作，檢查文字對齊、焦點與開關狀態。",
                self.forms(c, cx),
            ),
            2 => (
                "點選下拉選單切換排序方式，或從浮動選單開啟對話框。",
                self.menus(c, cx),
            ),
            _ => (
                "切換右上角的日夜模式，比較色彩對比和文字層級。",
                self.data(c, cx),
            ),
        };
        let content = col()
            .p(px(32.))
            .gap(px(22.))
            .child(
                row()
                    .child(
                        col()
                            .gap(px(4.))
                            .child(txt(TABS[self.tab], 26., c.ink).font_weight(FontWeight::BOLD))
                            .child(txt(intro, 14., c.muted)),
                    )
                    .child(div().flex_1())
                    .child(txt(format!("0{}   /   04", self.tab + 1), 14., c.muted)),
            )
            .child(body);
        let mut root = col()
            .relative()
            .size_full()
            .font_family(ui::FONT)
            .bg(rgb(c.bg))
            .text_color(rgb(c.ink))
            .child(bar)
            .child(c.rule())
            .child(
                div()
                    .id(format!("screen-{}", self.tab))
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .child(Colors::enter(!cx.reduce_motion(), content, TABS[self.tab])),
            )
            .child(
                row()
                    .h(px(40.))
                    .px(px(32.))
                    .child(txt("MORGAN UI    /    0.1.0", 12., c.muted))
                    .child(div().flex_1())
                    .child(txt(
                        if self.notice.is_empty() {
                            "互動展示　·　不儲存變更".to_owned()
                        } else {
                            format!("已試按　{}", self.notice)
                        },
                        13.,
                        c.muted,
                    )),
            );
        if self.dialog {
            let close = cx.listener(|g, _, _, cx| {
                g.dialog = false;
                cx.notify()
            });
            let panel = c
                .dialog("demo-dialog", 400.)
                .child(heading(
                    if self.notice.is_empty() {
                        "操作預覽"
                    } else {
                        self.notice
                    },
                    c,
                ))
                .child(c.label("這是展示用對話框。點選下方按鈕或背景即可返回。"))
                .child(
                    row().justify_end().child(
                        c.button("dismiss", "知道了", Button::Primary)
                            .on_click(close),
                    ),
                );
            root = root.child(
                row()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .justify_center()
                    .child(
                        div()
                            .id("overlay")
                            .absolute()
                            .inset_0()
                            .bg(rgba(0x12172266))
                            .occlude()
                            .on_click(cx.listener(|g, _, _, cx| {
                                g.dialog = false;
                                cx.notify()
                            })),
                    )
                    .child(Colors::enter(
                        !cx.reduce_motion(),
                        div().child(panel),
                        "modal",
                    )),
            );
        }
        root.child(ui::caption_buttons(c, w))
    }
}
fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            Colors::new(false).sync_theme(cx);
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1050.), px(745.)),
                    cx,
                ))),
                window_min_size: Some(size(px(936.), px(560.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Morgan UI Gallery".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(opts, cx, |w, cx| {
                let fields = vec![
                    AnyInputState::Input(
                        cx.new(|cx| InputState::new(w, cx).placeholder("輸入示範文字")),
                    ),
                    AnyInputState::Input(
                        cx.new(|cx| InputState::new(w, cx).masked(true).default_value("sample")),
                    ),
                    AnyInputState::Textarea(
                        cx.new(|cx| TextareaState::new(w, cx).placeholder("在這裡測試換行…")),
                    ),
                ];
                let sort = ui::dropdown_state(
                    ["最近使用", "名稱排序", "使用次數"]
                        .map(String::from)
                        .to_vec(),
                    Some(0),
                    w,
                    cx,
                );
                cx.new(|_| Gallery {
                    sort,
                    dark: false,
                    tab: 0,
                    icons: Default::default(),
                    fields,
                    checked: true,
                    dialog: false,
                    notice: "",
                })
            })
            .detach_and_log_err(cx);
        });
}
