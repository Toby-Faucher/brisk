use super::appinfo::fixture::appinfo;
use super::*;
use std::sync::Mutex;

const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

/// A GetItems item for `id` with a cover and hero under `HASH`.
fn item(id: u32) -> serde_json::Value {
    serde_json::json!({
        "appid": id,
        "assets": {
            "asset_url_format": format!("steam/apps/{id}/${{FILENAME}}?t=17"),
            "library_capsule": format!("{HASH}/library_600x900.jpg"),
            "library_hero": format!("{HASH}/library_hero.jpg"),
        }
    })
}

fn reply(items: Vec<serde_json::Value>) -> String {
    serde_json::json!({ "response": { "store_items": items } }).to_string()
}

fn new_url(id: u32, name: &str) -> String {
    format!("{HASHED_BASE}/{id}/{HASH}/{name}?t=17")
}

fn fixed_url(id: u32, name: &str) -> String {
    format!("{FIXED_BASE}/{id}/{name}")
}

/// The ids a request line asks about.
fn asked(line: &str) -> Vec<u32> {
    let q = line.split("input_json=").nth(1).unwrap();
    let q = q.split(' ').next().unwrap();
    let json = percent_encoding::percent_decode_str(q)
        .decode_utf8()
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["data_request"]["include_assets"], true);
    v["ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["appid"].as_u64().unwrap() as u32)
        .collect()
}

/// A fake Steam on loopback that answers with `answer(ids)`; keeps every request line.
fn fake(
    answer: impl Fn(&[u32]) -> (u16, String) + Send + 'static,
) -> (String, Arc<Mutex<Vec<String>>>) {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let lines = Arc::new(Mutex::new(vec![]));
    let seen = lines.clone();
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut c) = c else { return };
            let mut buf = vec![0u8; 16 << 10];
            let n = c.read(&mut buf).unwrap_or(0);
            let head = String::from_utf8_lossy(&buf[..n]).into_owned();
            let line = head.lines().next().unwrap_or("").to_string();
            let (code, body) = answer(&asked(&line));
            seen.lock().unwrap().push(line);
            let _ = write!(
                c,
                "HTTP/1.1 {code} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (base, lines)
}

fn cfg(d: &std::path::Path, base: &str) -> Config {
    let mut c = Config::from_env(d.join("dist"));
    c.data_dir = d.join("data");
    c.steam_dir = d.join("steam");
    c.steam_api_base = base.into();
    c.steam_key_file = d.join("key");
    std::fs::write(&c.steam_key_file, "SENTINELKEY\n").unwrap();
    c
}

fn write_appinfo(c: &Config, apps: &[(u32, &[(&str, &str)])]) {
    std::fs::create_dir_all(c.steam_dir.join("appcache")).unwrap();
    std::fs::write(
        c.steam_dir.join("appcache/appinfo.vdf"),
        appinfo(0x0756_4429, apps),
    )
    .unwrap();
}

/// Makes every saved entry due again.
fn expire(c: &Config) {
    let mut s = read_saved(c);
    s.values_mut().for_each(|e| e.due = 0);
    write_saved(c, &s);
}

#[test]
fn only_plain_files_on_steams_image_host() {
    for ok in [
        "logo.png",
        "library_600x900.jpg",
        "480bd879ac737921bfa2529a6fea15961267ad21/library_capsule_sc_schinese.jpg",
    ] {
        assert!(plain_file(ok), "{ok}");
    }
    for bad in [
        "",
        "logo",
        ".png",
        "logo.svg",
        "../logo.png",
        "..",
        "a/logo.png",
        "0123456789abcdef/../logo.png",
        "0123456789abcdef/a/logo.png",
        "0123456789abcdef/",
        "/logo.png",
        "//evil.example/logo.png",
        "https://evil.example/logo.png",
        "logo.png?x=1",
        "logo.png#x",
        "lo go.png",
        "lo)go.png",
        "lo\"go.png",
        "%2e%2e.png",
        "logo.tar.png",
    ] {
        assert!(!plain_file(bad), "{bad:?}");
    }
    assert!(!plain_file(&format!("{}.png", "a".repeat(65))));
}

#[test]
fn odd_replies_give_no_address() {
    let format = |f: &str| {
        let mut v = item(5);
        v["assets"]["asset_url_format"] = f.into();
        v
    };
    for bad in [
        format("https://evil.example/${FILENAME}"),
        format("steam/apps/6/${FILENAME}"),
        format("steam/apps/5/../6/${FILENAME}"),
        format("steam/apps/5/${FILENAME}?t=1&u=2"),
        format("steam/apps/5/${FILENAME})"),
        format("steam/apps/5/${FILENAME}?t="),
        serde_json::json!({ "appid": 5 }),
        serde_json::json!({ "appid": 5, "assets": "no" }),
        serde_json::json!({ "appid": 5, "assets": { "library_capsule": "a.jpg" } }),
    ] {
        let reply = serde_json::json!({ "response": { "store_items": [bad] } });
        let found = items(&reply).unwrap();
        assert!(
            found[&5].cover.is_none() && found[&5].hero.is_none(),
            "{reply}"
        );
    }
    let reply = serde_json::json!({ "response": { "store_items": [
        { "appid": "5" }, { "appid": 1u64 << 40 }, 7, item(5),
    ] } });
    let found = items(&reply).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[&5].cover.as_deref(),
        Some(new_url(5, "library_600x900.jpg").as_str())
    );
    for none in [serde_json::json!({}), serde_json::json!({ "response": [] })] {
        assert!(items(&none).is_none(), "{none}");
    }
}

#[tokio::test]
async fn asks_in_batches_without_the_key_and_then_not_again() {
    let (base, lines) = fake(|ids| (200, reply(ids.iter().map(|&i| item(i)).collect())));
    let d = tempfile::tempdir().unwrap();
    let c = cfg(d.path(), &base);
    let ids: Vec<u32> = (1..=120).collect();
    fetch(&c, ids.clone()).await;
    let sizes: Vec<usize> = lines
        .lock()
        .unwrap()
        .iter()
        .map(|l| asked(l).len())
        .collect();
    assert_eq!(sizes, [50, 50, 20]);
    for l in lines.lock().unwrap().iter() {
        assert!(!l.contains("key=") && !l.contains("SENTINELKEY"), "{l}");
    }
    let art = known(&c, &ids);
    assert_eq!(art[&120].cover, new_url(120, "library_600x900.jpg"));
    assert_eq!(art[&120].hero, new_url(120, "library_hero.jpg"));
    assert_eq!(art[&120].logo, fixed_url(120, "logo.png"));
    fetch(&c, ids).await;
    assert_eq!(lines.lock().unwrap().len(), 3);
    // Only the new game is asked about.
    fetch(&c, vec![1, 2, 500]).await;
    assert_eq!(asked(lines.lock().unwrap().last().unwrap()), [500]);
}

#[tokio::test]
async fn a_failure_keeps_what_was_known_and_ends_the_round() {
    let d = tempfile::tempdir().unwrap();
    let ids: Vec<u32> = (1..=120).collect();
    let (up, _) = fake(|ids| (200, reply(ids.iter().map(|&i| item(i)).collect())));
    fetch(&cfg(d.path(), &up), ids.clone()).await;
    for (code, body) in [
        (500, String::new()),
        (200, "not json".into()),
        (200, "{}".into()),
    ] {
        let (down, lines) = fake(move |_| (code, body.clone()));
        let c = cfg(d.path(), &down);
        expire(&c);
        fetch(&c, ids.clone()).await;
        assert_eq!(lines.lock().unwrap().len(), 1, "{code}");
        assert_eq!(
            known(&c, &ids)[&99].cover,
            new_url(99, "library_600x900.jpg")
        );
        // Every game waits before it is asked about again, the unsent batches too.
        let t = now();
        assert!(
            read_saved(&c)
                .values()
                .all(|e| e.due > t && e.due <= t + RETRY_S)
        );
    }
}

#[tokio::test]
async fn a_partial_reply_retries_the_missing_and_never_removes_a_file() {
    let d = tempfile::tempdir().unwrap();
    let (up, _) = fake(|_| (200, reply(vec![item(1), item(2)])));
    fetch(&cfg(d.path(), &up), vec![1, 2]).await;
    // Now: 1 without assets, 2 left out.
    let (partial, _) = fake(|_| (200, reply(vec![serde_json::json!({ "appid": 1 })])));
    let c = cfg(d.path(), &partial);
    expire(&c);
    fetch(&c, vec![1, 2]).await;
    let art = known(&c, &[1, 2]);
    for id in [1, 2] {
        assert_eq!(art[&id].cover, new_url(id, "library_600x900.jpg"));
        assert_eq!(art[&id].hero, new_url(id, "library_hero.jpg"));
    }
    let (saved, t) = (read_saved(&c), now());
    assert!(saved[&1].due > t + RETRY_S);
    assert!(saved[&2].due <= t + RETRY_S);
}

#[tokio::test]
async fn steams_client_file_fills_the_logo_and_any_gap() {
    let d = tempfile::tempdir().unwrap();
    let (up, _) = fake(|_| (200, reply(vec![item(1)])));
    let c = cfg(d.path(), &up);
    let local: &[(&str, &str)] = &[
        ("library_capsule", "aaaaaaaaaaaaaaaa/c.jpg"),
        ("library_hero", "bbbbbbbbbbbbbbbb/h.jpg"),
        ("library_logo", "cccccccccccccccc/logo.png"),
    ];
    let plain: &[(&str, &str)] = &[
        ("library_capsule", "library_600x900.jpg"),
        ("library_logo", "logo.png"),
    ];
    let odd: &[(&str, &str)] = &[("library_logo", "cccccccccccccccc/../../x.png")];
    write_appinfo(&c, &[(1, local), (2, local), (3, plain), (4, odd)]);
    let at = |id: u32, file: &str| format!("{HASHED_BASE}/{id}/{file}");

    // Before Steam has been asked.
    let art = known(&c, &[1, 2, 3, 4]);
    assert_eq!(art[&1].cover, at(1, "aaaaaaaaaaaaaaaa/c.jpg"));
    assert_eq!(art[&1].hero, at(1, "bbbbbbbbbbbbbbbb/h.jpg"));
    assert_eq!(art[&1].logo, at(1, "cccccccccccccccc/logo.png"));
    // A plain name is what the fixed address serves already, and an odd one is ignored.
    assert_eq!(art[&3].cover, fixed_url(3, "library_600x900.jpg"));
    assert_eq!(art[&3].logo, fixed_url(3, "logo.png"));
    assert_eq!(art[&4].logo, fixed_url(4, "logo.png"));

    fetch(&c, vec![1]).await;
    let art = known(&c, &[1, 2]);
    assert_eq!(art[&1].cover, new_url(1, "library_600x900.jpg"));
    assert_eq!(art[&1].logo, at(1, "cccccccccccccccc/logo.png"));
    assert_eq!(art[&2].cover, at(2, "aaaaaaaaaaaaaaaa/c.jpg"));
}
