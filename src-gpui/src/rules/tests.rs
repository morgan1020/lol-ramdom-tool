use super::*;
use crate::data::stats::record;
use sha2::{Digest, Sha256};

#[test]
fn every_ticket_matches_javascript() {
    // SHA-256 of JSON.stringify(drawAssignments(...)) + LF for each ticket,
    // using the mixed-radix picker from tests/draw.test.js in ascending order.
    let players = ["A", "B", "C", "D", "E"];
    for (n, total, prefs, expected) in [
        (
            1,
            20,
            json!({}),
            "051d7f975590890069bac5796af8dedb42a276040c67a7429862be1833b5256a",
        ),
        (
            2,
            300,
            json!({}),
            "73629ee3253ce324d6e5d63122af1d04be2a881d34b499190fd96c701b2104a1",
        ),
        (
            3,
            3000,
            json!({}),
            "7a5834d06e9a27810fa19597e7f58a45a9374b444d133289271780fb1379538e",
        ),
        (
            4,
            15960,
            json!({}),
            "8df79e9e33207f6f6564217df48e17251d3ce7209f076009471c840acf1193ec",
        ),
        (
            5,
            120,
            json!({}),
            "a912d9a1ec9392042d777cfc184141c80a9ee2a2f69ba9dc06113a1cd2d2bb6b",
        ),
        (
            5,
            24,
            json!({"C":"中路"}),
            "d5188ef2c27d48f0ad6135e597b6a1968a5d16b78e4f063c09aa2f5f908b1714",
        ),
        (
            4,
            798,
            json!({"B":"上路","D":"輔助"}),
            "35e79b142980a2c9c213b3ffe0df7f85cb6f9acc7a3729e766821606f0837a62",
        ),
    ] {
        let names = json!(&players[..n]);
        let mut hash = Sha256::new();
        for mut ticket in 0..total {
            let mut denominator = 1;
            let result = draw_with(&names, &prefs, |size| {
                denominator *= size;
                let i = ticket % size;
                ticket /= size;
                i
            })
            .unwrap();
            assert_eq!(denominator, total);
            hash.update(result.to_string().as_bytes());
            hash.update(b"\n");
        }
        assert_eq!(format!("{:x}", hash.finalize()), expected, "{n} 人 {prefs}");
    }
}

#[test]
fn manual_board_validates_and_preserves_results_on_errors() {
    let mut board = json!({});
    for invalid in [
        " ",
        "__proto__",
        "constructor",
        "prototype",
        "A\nB",
        &"🦀".repeat(101),
    ] {
        assert!(add(&mut board, invalid).is_err());
    }
    for name in [" 甲 ", "乙", "丙", "丁", "戊"] {
        add(&mut board, name).unwrap();
    }
    designate(&mut board, "乙", "打野").unwrap();
    board["result"] = json!({"id":"keep"});
    assert!(add(&mut board, "甲").is_err());
    assert!(add(&mut board, "己").is_err());
    assert!(designate(&mut board, "甲", "未知").is_err());
    assert_eq!(board["result"]["id"], "keep");
    remove(&mut board, "乙");
    assert!(board["result"].is_null());
    assert_eq!(board["preferences"], json!({}));
    designate(&mut board, "甲", "上路").unwrap();
    designate(&mut board, "丙", "上路").unwrap();
    assert_eq!(
        draw(&board["players"], &board["preferences"]).unwrap_err(),
        "指定位置重複：上路"
    );
    designate(&mut board, "丙", "").unwrap();
    let result = draw_with(&board["players"], &board["preferences"], |_| 0).unwrap();
    assert_eq!(result[0]["main"], "上路");
    assert_eq!(result[0]["name"], "甲");
}

#[test]
fn malformed_input_cannot_score() {
    for players in [
        json!([]),
        json!([" A", "A"]),
        json!([1]),
        json!(["1", "2", "3", "4", "5", "6"]),
    ] {
        assert!(draw(&players, &json!({})).is_err());
    }
    for prefs in [json!(null), json!([]), json!({"A":"未知"}), json!({"A":42})] {
        assert!(draw(&json!(["A"]), &prefs).is_err());
    }
    assert!(record(json!({}), &json!([{"name":"A","main":"未知"}])).is_err());
}

#[test]
fn half_points_and_labels_do_not_merge_storage_keys() {
    let players = json!([{"name":"玩家#TW1"},{"name":"玩家#TW2"}]);
    let mut stats = remember(&json!({}), "玩家#TW1").unwrap();
    assert_eq!(stats["玩家#TW1"]["中路"], 0);
    let results = draw_with(&players, &json!({}), |_| 0).unwrap();
    stats = record(stats, &results).unwrap();
    assert_eq!(stats["玩家#TW1"]["上路"], 1);
    assert_eq!(stats["玩家#TW1"]["打野"], 0.5);
    assert_eq!(stats["玩家#TW2"]["打野"], 1);
    assert!(stats.get("玩家").is_none());
    assert_eq!(grouped(&stats)["玩家"]["打野"], 1.5);
    assert_eq!(sorted_names(&stats), ["玩家#TW1", "玩家#TW2"]);
    assert_eq!(
        labels(&players),
        json!({"玩家#TW1":"玩家 · 1","玩家#TW2":"玩家 · 2"})
    );
    assert_eq!(labels(&json!(["甲#1", "甲#2", "甲 · 1"]))["甲#1"], "甲 · 2");
}

#[test]
fn sort_uses_points_then_traditional_chinese_order() {
    let stats = json!({"丁":{"中路":1},"乙":{"打野":1},"甲":{"上路":1.5}});
    assert_eq!(sorted_names(&stats), ["甲", "乙", "丁"]);
}

#[test]
fn pools_match_the_versioned_snapshot_and_filter_only_for_browsing() {
    let positions: Value =
        serde_json::from_str(include_str!("../../../src/data/champion-positions.json")).unwrap();
    assert_eq!(positions["version"], champion_version());
    for (role, key) in ROLES.into_iter().zip(KEYS) {
        let pool = champions(role, "");
        assert!(pool.len() >= 10);
        let ids: Vec<_> = pool.iter().map(|c| &c["id"]).collect();
        assert_eq!(positions["positions"][key], json!(ids));
        assert!(champions(key, "無此英雄").is_empty());
        assert_eq!(champions(role, ""), pool);
    }
    assert_eq!(champions("ALL", " aAtRoX ")[0]["name"], "厄薩斯");
    assert_eq!(champions("上路", "厄薩斯")[0]["id"], "Aatrox");
    assert_eq!(champions("UTILITY", ""), champions("輔助", ""));
    assert!(draw_champion("未知").is_err());
}
