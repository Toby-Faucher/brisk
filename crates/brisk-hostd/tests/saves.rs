mod common;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use brisk_hostd::http::{AppState, router};
use common::*;
use std::sync::Arc;
use tower::ServiceExt;

const LIB: &str = r#"{"v":1,"games":[
 {"id":"emu:dolphin:rmce01","emulator":"dolphin","system":"wii","file":"/x/a.iso","name":"Wii game"},
 {"id":"emu:dolphin:gale01","emulator":"dolphin","system":"gamecube","file":"/x/b.iso","name":"GC game"},
 {"id":"emu:dolphin:no-header","emulator":"dolphin","system":"wii","file":"/x/c.iso","name":"Slug id"},
 {"id":"emu:dolphin:nosystem","emulator":"dolphin","file":"/x/d.iso","name":"No system"},
 {"id":"emu:dolphin:othersystem","emulator":"dolphin","system":"nes","file":"/x/e.nes","name":"Other"}]}"#;

fn setup_dir(with: bool) -> Steam {
    let mut s = steam("http://127.0.0.1:1", "http://127.0.0.1:1", None);
    s.cfg.dolphin_user_dir = s._t.path().join("dolphin-user");
    std::fs::create_dir_all(&s.cfg.data_dir).unwrap();
    std::fs::write(s.cfg.data_dir.join("library.json"), LIB).unwrap();
    if with {
        let u = s.cfg.dolphin_user_dir.clone();
        std::fs::create_dir_all(u.join("StateSaves")).unwrap();
        std::fs::write(u.join("StateSaves/RMCE01.s03"), b"12345").unwrap();
        let d = u.join("Wii/title/00010000/524d4345/data");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a"), b"12").unwrap();
        std::fs::create_dir_all(u.join("GC")).unwrap();
        std::fs::write(u.join("GC/MemoryCardA.USA.raw"), b"x").unwrap();
    }
    s
}

#[tokio::test]
async fn saves_route_lists_items_and_hides_the_dir() {
    let s = setup_dir(true);
    let (st, v) = get_json(&s.cfg, "/api/games/emu:dolphin:rmce01/saves").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["available"], true);
    assert_eq!(v["userDir"], "Dolphin user folder");
    let kinds: Vec<_> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert!(
        kinds.contains(&"state") && kinds.contains(&"nand-save"),
        "{v}"
    );
    assert!(!kinds.contains(&"memory-card"));
    assert!(
        !v.to_string().contains(s._t.path().to_str().unwrap()),
        "no absolute path"
    );
    let (_, g) = get_json(&s.cfg, "/api/games/emu:dolphin:gale01/saves").await;
    assert_eq!(g["items"][0]["kind"], "memory-card");
    assert!(g["items"][0]["note"].is_string());
}

#[tokio::test]
async fn saves_route_edges() {
    let s = setup_dir(false);
    let (st, v) = get_json(&s.cfg, "/api/games/emu:dolphin:rmce01/saves").await;
    assert_eq!(
        (st, v["available"].clone(), v["items"].clone()),
        (StatusCode::OK, false.into(), serde_json::json!([]))
    );
    assert_eq!(v["codeMissing"], false);
    // a slug id and no game file to read the code from: a 200 that says so
    let s = setup_dir(true);
    let (st, v) = get_json(&s.cfg, "/api/games/emu:dolphin:no-header/saves").await;
    assert_eq!(
        (st, v["items"].as_array().unwrap().len()),
        (StatusCode::OK, 0)
    );
    assert_eq!(v["codeMissing"], true);
    // no system and no file: the same
    let (st, v) = get_json(&s.cfg, "/api/games/emu:dolphin:nosystem/saves").await;
    assert_eq!((st, &v["codeMissing"]), (StatusCode::OK, &true.into()));
    // another system: no saves cap, 404; unknown game 404; no secret 403
    for u in ["emu:dolphin:othersystem", "emu:dolphin:nope", "steam:620"] {
        let (st, _) = get_json(&s.cfg, &format!("/api/games/{u}/saves")).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{u}");
    }
    let r = router(Arc::new(AppState::new(s.cfg.clone())))
        .oneshot(
            Request::builder()
                .uri("/api/games/emu:dolphin:rmce01/saves")
                .header("host", H)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn no_store_and_caps_by_system() {
    let s = setup_dir(true);
    let r = router(Arc::new(AppState::new(s.cfg.clone())))
        .oneshot(
            Request::builder()
                .uri("/api/games/emu:dolphin:rmce01/saves")
                .header("host", H)
                .header("x-brisk-secret", SECRET)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.headers()["cache-control"], "no-store");
    let (v, _) = games_json(&s.cfg, "/api/games").await;
    let saves = |id: &str| {
        v["games"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["id"] == id)
            .unwrap()["caps"]["saves"]
            .clone()
    };
    assert_eq!(saves("emu:dolphin:rmce01"), true);
    assert_eq!(saves("emu:dolphin:gale01"), true);
    assert_eq!(saves("emu:dolphin:nosystem"), true);
    assert_eq!(saves("emu:dolphin:othersystem"), false);
}

#[tokio::test]
async fn saves_route_finds_the_disc_id_in_an_alias() {
    let s = setup_dir(true);
    let lib = r#"{"v":1,"games":[{"id":"emu:dolphin:mario-kart-wii","aliases":["emu:dolphin:RMCE01"],
      "emulator":"dolphin","system":"wii","file":"/x/a.iso","name":"Mario Kart Wii"}]}"#;
    std::fs::write(s.cfg.data_dir.join("library.json"), lib).unwrap();
    let (st, v) = get_json(&s.cfg, "/api/games/emu:dolphin:mario-kart-wii/saves").await;
    assert_eq!(st, StatusCode::OK);
    assert!(
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "state"),
        "{v}"
    );
}

#[tokio::test]
async fn saves_route_reads_the_code_from_the_game_file() {
    let s = setup_dir(true);
    let iso = s._t.path().join("mario.iso");
    let mut head = vec![0u8; 0x60];
    head[..6].copy_from_slice(b"RMCE01");
    head[0x18..0x1C].copy_from_slice(&[0x5D, 0x1C, 0x9E, 0xA3]);
    std::fs::write(&iso, head).unwrap();
    let lib = serde_json::json!({"v": 1, "games": [{"id": "emu:dolphin:mario-kart-wii",
        "emulator": "dolphin", "system": "wii", "file": iso, "name": "Mario Kart Wii"}]});
    std::fs::write(s.cfg.data_dir.join("library.json"), lib.to_string()).unwrap();
    let url = "/api/games/emu:dolphin:mario-kart-wii/saves";
    let (_, v) = get_json(&s.cfg, url).await;
    assert_eq!(v["items"].as_array().unwrap().len(), 2, "{v}");
    assert_eq!(v["codeMissing"], false);
    // a save folder with nothing in it is no save
    let u = &s.cfg.dolphin_user_dir;
    std::fs::remove_file(u.join("Wii/title/00010000/524d4345/data/a")).unwrap();
    std::fs::remove_file(u.join("StateSaves/RMCE01.s03")).unwrap();
    let (_, v) = get_json(&s.cfg, url).await;
    assert_eq!(v["items"], serde_json::json!([]));
}

#[tokio::test]
async fn saves_route_lists_a_melonds_game_from_its_rom_folder() {
    let mut s = setup_dir(false);
    let nds = s._t.path().join("games/nds");
    std::fs::create_dir_all(&nds).unwrap();
    std::fs::write(nds.join("Kart DS.nds"), b"rom").unwrap();
    std::fs::write(nds.join("Kart DS.sav"), b"12345").unwrap();
    std::fs::write(nds.join("Kart DS.ml2"), b"12").unwrap();
    s.cfg.melonds_dir = s._t.path().join("melonDS");
    let lib = serde_json::json!({"v": 1, "games": [{"id": "emu:melonds:kart-ds", "emulator": "melonds",
        "system": "nds", "file": nds.join("Kart DS.nds"), "name": "Kart DS"}]});
    std::fs::write(s.cfg.data_dir.join("library.json"), lib.to_string()).unwrap();
    let (st, v) = get_json(&s.cfg, "/api/games/emu:melonds:kart-ds/saves").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["available"], true);
    let mut got: Vec<_> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["kind"].as_str().unwrap(), i["path"].as_str().unwrap()))
        .collect();
    got.sort();
    assert_eq!(
        got,
        [("game-save", "Kart DS.sav"), ("state", "Kart DS.ml2")]
    );
    assert!(!v.to_string().contains(s._t.path().to_str().unwrap()));
    let (g, _) = games_json(&s.cfg, "/api/games").await;
    let ds = g["games"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["id"] == "emu:melonds:kart-ds")
        .unwrap();
    assert_eq!(ds["caps"]["saves"], true);
}

#[tokio::test]
async fn saves_route_says_what_is_backed_up() {
    let s = setup_dir(true);
    let url = "/api/games/emu:dolphin:rmce01/saves";
    let (_, v) = get_json(&s.cfg, url).await;
    assert_eq!(
        v["backups"],
        serde_json::json!({"count": 0, "bytes": 0, "last": null, "shared": false, "problem": null})
    );
    let d = s.cfg.data_dir.join("save-backups/emu_dolphin_rmce01");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("2026-03-12_17-47-29.tar.gz"), b"12345").unwrap();
    std::fs::write(d.join("2026-03-11_17-47-29.tar.gz"), b"123").unwrap();
    std::fs::write(d.join("notes.txt"), b"not a backup").unwrap();
    let (_, v) = get_json(&s.cfg, url).await;
    assert_eq!(v["backups"]["count"], 2);
    assert_eq!(v["backups"]["bytes"], 8);
    assert_eq!(v["backups"]["last"], 1_773_337_649);
}
