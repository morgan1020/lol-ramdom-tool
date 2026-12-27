//! Statistics are stored per complete Riot ID. Aggregate only for display.
use crate::{
    data,
    rules::{self, ROLES},
    Board,
};
use gpui_kit::{prelude::*, *};
use serde_json::{json, Value};
use std::io::Read;

const LIMIT: u64 = 5 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct Statistics {
    selected: String,
    pending: bool,
    confirm: Option<Confirmation>,
    status: String,
    listing: Option<Listing>,
}

struct Listing {
    grouped: Value,
    names: Vec<String>,
}

struct Confirmation {
    previous: Value,
    import: Option<Preview>,
}

#[derive(Debug)]
struct Preview {
    text: String,
    filename: String,
    sample: String,
    count: usize,
    overlaps: usize,
    merged: usize,
    replace: bool,
}

impl Statistics {
    pub(crate) fn reset(&mut self) {
        self.confirm = None;
        self.status.clear();
        self.listing = None;
    }
}

fn preview(current: &Value, filename: String, mut file: impl Read) -> Result<Preview, String> {
    let mut text = String::new();
    file.by_ref()
        .take(LIMIT + 1)
        .read_to_string(&mut text)
        .map_err(|_| "無法讀取統計檔，請選擇 UTF-8 編碼的 JSON 檔案。")?;
    let incoming = data::import(current, &text, "replace")?;
    let records = incoming.as_object().ok_or("統計資料格式錯誤")?;
    let existing = current.as_object().ok_or("統計資料尚未載入")?;
    let count = records.len();
    let labels = rules::labels(&json!(records.keys().collect::<Vec<_>>()));
    let mut sample = records
        .keys()
        .take(5)
        .filter_map(|k| labels[k].as_str())
        .collect::<Vec<_>>()
        .join("、");
    if count > 5 {
        sample.push('…');
    }
    let overlaps = records
        .keys()
        .filter(|id| existing.contains_key(*id))
        .count();
    Ok(Preview {
        text,
        filename,
        sample,
        count,
        overlaps,
        merged: existing.len() + count - overlaps,
        replace: false,
    })
}

fn pick_file(current: &Value) -> Result<Option<Preview>, String> {
    let Some(path) = rfd::FileDialog::new()
        .set_title("匯入統計")
        .add_filter("JSON 統計", &["json"])
        .pick_file()
    else {
        return Ok(None);
    };
    let filename = path
        .file_name()
        .ok_or("請選擇統計檔")?
        .to_string_lossy()
        .into_owned();
    let file = std::fs::File::open(path).map_err(|_| "無法讀取檔案，請確認存取權限。")?;
    if !file.metadata().is_ok_and(|info| info.is_file()) {
        return Err("請選擇統計檔".into());
    }
    preview(current, filename, file).map(Some)
}

fn row() -> Div {
    div().flex().flex_row().items_center().flex_wrap().gap_2()
}
fn column() -> Div {
    div().flex().flex_col().gap_3()
}

impl Board {
    pub(crate) fn statistics_event(&mut self, tag: &str, v: &Value, _cx: &mut Context<Self>) {
        if matches!(tag, "app:stats" | "ready" | "ui:remember") {
            self.statistics.listing = None;
        }
        if !matches!(
            tag,
            "stats:export" | "stats:folder" | "stats:saved" | "stats:cleared"
        ) {
            return;
        }
        self.statistics.pending = false;
        let status = if v["ok"] != true {
            v["message"]
                .as_str()
                .unwrap_or("統計資料操作失敗")
                .to_owned()
        } else if matches!(tag, "stats:saved" | "stats:cleared") {
            let data = &v["value"];
            if data["stats"].is_object()
                && data["revision"].as_u64() >= self.data["revision"].as_u64()
            {
                self.data["stats"] = data["stats"].clone();
                self.data["revision"] = data["revision"].clone();
            }
            self.statistics.listing = None;
            self.set("stats:search", "");
            if tag == "stats:cleared" {
                "已清空歷史紀錄。"
            } else {
                "統計已匯入並儲存。"
            }
            .into()
        } else if tag == "stats:export" && v["value"]["canceled"] != true {
            "已匯出統計備份。".into()
        } else {
            String::new()
        };
        self.statistics.status = status.clone();
        if !status.is_empty() {
            self.notice = status;
        }
    }

    pub(crate) fn statistics_action(
        &mut self,
        action: &str,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.statistics.pending {
            return;
        }
        match action {
            "stats:import" => {
                self.panel = "stats".into();
                self.statistics.reset();
                self.statistics.pending = true;
                let previous = self.data["stats"].clone();
                let picker = cx.background_executor().spawn(async move {
                    let result = pick_file(&previous);
                    (result, previous)
                });
                cx.spawn(async move |this, cx| {
                    let (result, previous) = picker.await;
                    let _ = this.update(cx, |s, cx| {
                        s.statistics.pending = false;
                        if s.panel == "stats" {
                            match result {
                                Ok(Some(p)) => {
                                    s.statistics.confirm = Some(Confirmation {
                                        previous,
                                        import: Some(p),
                                    })
                                }
                                Ok(None) => {}
                                Err(message) => s.statistics.status = message,
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            "stats:export" | "stats:folder" => {
                self.statistics.pending = true;
                self.request(
                    if action == "stats:export" {
                        "data:export-stats"
                    } else {
                        "data:open-folder"
                    },
                    vec![],
                    action,
                );
            }
            "stats:clear" => {
                self.statistics.confirm = Some(Confirmation {
                    previous: self.data["stats"].clone(),
                    import: None,
                });
            }
            "stats:merge" | "stats:replace" => {
                if let Some(p) = self
                    .statistics
                    .confirm
                    .as_mut()
                    .and_then(|c| c.import.as_mut())
                {
                    p.replace = action == "stats:replace";
                }
            }
            "stats:confirm" => {
                let Some(c) = self.statistics.confirm.take() else {
                    return;
                };
                if self.data["stats"] != c.previous {
                    self.statistics.status = "統計已變更，請重新確認。".into();
                    return;
                }
                self.statistics.pending = true;
                if let Some(p) = c.import {
                    let mode = if p.replace { "replace" } else { "merge" };
                    self.request(
                        "data:import-stats",
                        vec![Value::String(p.text), json!(mode), c.previous],
                        "stats:saved",
                    );
                } else {
                    self.request(
                        "data:save-stats",
                        vec![json!({}), Value::Null, c.previous],
                        "stats:cleared",
                    );
                }
            }
            "stats:cancel" => self.statistics.confirm = None,
            _ => {
                if let Some(name) = action.strip_prefix("stats:select:") {
                    self.statistics.selected = name.to_owned();
                }
            }
        }
    }

    fn confirmation_panel(&self, c: &Confirmation, cx: &mut Context<Self>) -> Div {
        let mut panel = column();
        let submit = if let Some(p) = &c.import {
            panel = panel
                .child(self.label("匯入預覽"))
                .child(self.label(p.filename.clone()))
                .child(self.label(p.sample.clone()))
                .child(self.label(format!(
                    "共 {} 筆，其中 {} 筆識別碼與現有紀錄相同。",
                    p.count, p.overlaps
                )))
                .child(
                    row()
                        .child(self.btn(
                            if p.replace {
                                "合併名單"
                            } else {
                                "✓ 合併名單"
                            },
                            "stats:merge",
                            cx,
                        ))
                        .child(self.btn(
                            if p.replace {
                                "✓ 取代全部統計"
                            } else {
                                "取代全部統計"
                            },
                            "stats:replace",
                            cx,
                        )),
                );
            if p.replace {
                panel = panel
                    .child(self.label(format!("現有統計將全部取代，匯入後保留 {} 筆。", p.count)));
                "確認取代全部紀錄"
            } else {
                panel = panel.child(self.label(format!(
                    "相同識別碼的點數以匯入檔為準，其他紀錄保留。合併後共 {} 筆。",
                    p.merged
                )));
                "確認合併匯入"
            }
        } else {
            panel = panel
                .child(self.label("清空歷史統計？"))
                .child(self.label("分路統計與歷史玩家名單將一併清空。需要保留時，請先匯出備份。"));
            "確認清空紀錄"
        };
        panel.child(
            row()
                .child(self.btn("取消", "stats:cancel", cx))
                .child(self.btn(submit, "stats:confirm", cx)),
        )
    }

    pub(crate) fn statistics_panel(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        if self.statistics.pending {
            return column().child(self.label("正在處理統計資料…"));
        }
        if let Some(c) = &self.statistics.confirm {
            return self.confirmation_panel(c, cx);
        }
        let mut panel = column().child(
            row()
                .child(self.btn("匯入統計", "stats:import", cx))
                .child(self.btn("匯出統計", "stats:export", cx))
                .child(self.btn("資料夾", "stats:folder", cx)),
        );
        if !self.statistics.status.is_empty() {
            panel = panel.child(self.label(self.statistics.status.clone()));
        }
        if self.statistics.listing.is_none() {
            let grouped = rules::grouped(&self.data["stats"]);
            let names = rules::sorted_names(&grouped);
            self.statistics.listing = Some(Listing { grouped, names });
        }
        if self.statistics.listing.as_ref().unwrap().names.is_empty() {
            return panel.child(self.label("尚無統計紀錄。抽一次分路，就能看到每位玩家的分布。"));
        }
        panel = panel.child(self.input("stats:search", "搜尋玩家", w, cx));
        let q = self.get("stats:search").trim().to_lowercase();
        let listing = self.statistics.listing.as_ref().unwrap();
        let names: Vec<_> = listing
            .names
            .iter()
            .filter(|n| q.is_empty() || n.to_lowercase().contains(&q))
            .collect();
        if names.is_empty() {
            return panel.child(self.label("找不到相符的玩家。"));
        }
        let name = names
            .iter()
            .copied()
            .find(|n| **n == self.statistics.selected)
            .unwrap_or(names[0]);
        let c = self.board_colors();
        let selected = name.clone();
        let entries: Vec<String> = names.into_iter().cloned().collect();
        let players = column()
            .w(px(204.))
            .flex_none()
            .child(self.section(&format!(
                "玩家 · {} 人{}",
                entries.len(),
                if entries.len() > 6 {
                    "　捲動查看更多"
                } else {
                    ""
                }
            )))
            .child(
                uniform_list(
                    SharedString::from(format!("stats-names-{q}")),
                    entries.len(),
                    cx.processor(move |b, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|i| {
                                let n = &entries[i];
                                let active = n == &selected;
                                let action = format!("stats:select:{n}");
                                div()
                                    .id(("player", i))
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .h(px(37.))
                                    .px_2()
                                    .rounded(px(8.))
                                    .when(active, |r| r.bg(rgb(c.bg)).child(b.sym("check")))
                                    .hover(move |s| s.bg(rgb(c.hover)))
                                    .cursor_pointer()
                                    .child(b.label(n).truncate().flex_1().min_w(px(0.)))
                                    .on_click(cx.listener(move |b, _, w, cx| b.act(&action, w, cx)))
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .h(px(225.))
                .w_full(),
            );
        let (total, points, percentages, insight) = distribution(&listing.grouped[name.as_str()]);
        let mut chart = column()
            .flex_1()
            .min_w(px(0.))
            .child(
                self.label(name)
                    .truncate()
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(17.)),
            )
            .child(
                self.label(format!("分路占比　共 {total} 點　·　{insight}"))
                    .text_color(rgb(c.muted)),
            );
        let max = points.iter().copied().fold(0., f64::max);
        for (i, role) in ROLES.iter().enumerate() {
            let share = percentages[i];
            let leading = max > 0. && max == points[i];
            let color = c.chart_color(leading);
            let track = c.meter(
                format!("bar-{name}-{i}"),
                (share / 100.) as f32,
                color,
                i,
                self.motion && !cx.reduce_motion(),
            );
            let ratio = if total > 0. {
                format!("{share:.1}%")
            } else {
                "—".into()
            };
            let line = row()
                .flex_nowrap()
                .h(px(28.))
                .child(
                    svg()
                        .data(crate::ui::lane_glyph(i))
                        .size(px(16.))
                        .text_color(rgb(color)),
                )
                .child(self.label(*role))
                .child(track)
                .child(
                    self.label(format!("{} 點", points[i]))
                        .w(px(74.))
                        .text_right(),
                )
                .child(self.label(ratio).w(px(60.)).text_right());
            chart = chart.child(line);
        }
        panel
            .child(div().flex().gap_5().child(players).child(chart))
            .child(self.rule())
            .child(self.label("主位 1 點，副位 0.5 點。同名玩家合計，重抽也會計入。"))
            .child(row().child(self.btn("清空所有玩家統計", "stats:clear", cx)))
    }
}

fn distribution(counts: &Value) -> (f64, [f64; 5], [f64; 5], String) {
    let points = ROLES.map(|role| counts[role].as_f64().unwrap_or_default().max(0.));
    let total = points.iter().sum::<f64>();
    if total == 0. {
        return (0., points, [0.; 5], "尚無抽籤紀錄".into());
    }
    let percentages = points.map(|p| (p * 1000. / total).round() / 10.);
    let max = points.iter().copied().fold(0., f64::max);
    let leaders: Vec<_> = (0..5)
        .filter(|&i| points[i] == max)
        .map(|i| ROLES[i])
        .collect();
    let insight = match leaders.as_slice() {
        [first] if max == total => format!("{first}包辦全部點數"),
        [first] if points.iter().all(|p| *p > 0.) => format!("五路都有分，{first}領先"),
        [first] => format!("{first}領先，占 {}%", (max * 1000. / total).round() / 10.),
        [_, _, _, _, _] => "五路平手，各占 20%".into(),
        _ => format!("{}並列第一", leaders.join("、")),
    };
    (total, points, percentages, insight)
}

#[cfg(test)]
mod tests {
    use super::{data, distribution, preview};
    use serde_json::json;

    #[::core::prelude::v1::test]
    fn shares_round_for_display_but_rank_by_exact_points() {
        let (total, _, pct, insight) = distribution(&json!({"中路":1,"下路":0.5}));
        assert_eq!(total, 1.5);
        assert_eq!(pct, [0., 0., 66.7, 33.3, 0.]);
        assert_eq!(insight, "中路領先，占 66.7%");
        assert_eq!(
            distribution(&json!({"打野":1000,"中路":1000.5})).3,
            "中路領先，占 50%"
        );
        assert_eq!(
            distribution(&json!({"打野":2,"中路":2})).3,
            "打野、中路並列第一"
        );
        assert_eq!(distribution(&json!({})).3, "尚無抽籤紀錄");
    }

    #[::core::prelude::v1::test]
    fn import_preview_counts_exact_ids_and_matches_commit() {
        let current = json!({"甲#1":{"上路":1},"乙":{}});
        let source = json!({"甲#1":{"中路":0.5},"甲#2":{}}).to_string();
        let p = preview(&current, "test.json".into(), source.as_bytes()).unwrap();
        assert_eq!((p.count, p.overlaps, p.merged), (2, 1, 3));
        assert_eq!(p.sample, "甲 · 1、甲 · 2");
        let merged = data::import(&current, &p.text, "merge").unwrap();
        assert_eq!(merged.as_object().unwrap().len(), p.merged);
        assert_eq!(merged["甲#1"]["上路"], 0);
        assert_eq!(merged["甲#1"]["中路"], 0.5);
        assert_eq!(merged, data::import(&merged, &p.text, "merge").unwrap());
        assert_eq!(
            data::import(&current, &p.text, "replace")
                .unwrap()
                .as_object()
                .unwrap()
                .len(),
            p.count
        );
        assert!(preview(&current, String::new(), b"bad".as_slice()).is_err());
        assert!(preview(&current, String::new(), std::io::repeat(b' ')).is_err());
    }
}
