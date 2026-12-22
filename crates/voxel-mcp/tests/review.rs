//! Reviews over MCP: an agent puts sounds and animations up, a person
//! answers on the page (here: the same HTTP calls the page makes), and
//! the agent reads the answers.

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn start(root: &std::path::Path) -> InProcess {
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(root.to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;
    c
}

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

async fn refused(c: &mut InProcess, tool: &str, args: Value) -> String {
    let a = c.call(tool, args).await.unwrap();
    assert!(!a.ok, "{tool} should refuse: {}", a.text);
    a.text
}

/// Status and body of one HTTP call to `url` + `path`.
async fn http(url: &str, method: &str, path: &str, body: &str) -> (u16, String) {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, base) = rest.split_once('/').unwrap();
    let mut s = tokio::net::TcpStream::connect(host).await.unwrap();
    let req = format!(
        "{method} /{base}{path} HTTP/1.1\r\nhost: {host}\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).await.unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).await.unwrap();
    let text = String::from_utf8_lossy(&out).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    (head.split(' ').nth(1).unwrap().parse().unwrap(), body.to_string())
}

fn item<'a>(r: &'a Value, id: &str) -> &'a Value {
    r["items"].as_array().unwrap().iter().find(|i| i["id"] == id).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_person_judges_and_the_agent_reads_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    ok(
        &mut c,
        "sound_write",
        json!({"name": "pickup", "source": "tempo 300\nvoice c = chip\nc: | (B5 E6) - - . |"}),
    )
    .await;
    let items = json!([
        {"meant": "picking up a coin </script><b>", "show": [{"sound": "pickup"}]},
        {"meant": "calm walk", "show": [{"rig": "player", "clip": "walk", "sound": "step", "sound_at_s": 0.1}]},
        {"id": "hop", "meant": "a small hop", "show": [{"sound": "jump"}, {"sound": "whoosh", "label": "airy"}]},
        {"id": "copy", "meant": "the same coin", "show": [{"source": "tempo 300\nvoice c = chip\nc: | (B5 E6) - - . |"}], "original": {"sound": "coin"}},
    ]);
    let open = ok(&mut c, "review_open", json!({"name": "first", "items": items})).await;
    assert_eq!((&open["round"], &open["items"]), (&json!(1), &json!(4)), "{open}");
    let url = open["url"].as_str().unwrap().to_string();
    assert!(url.starts_with("http://127.0.0.1:"), "{url}");
    assert!(open.get("phone_url").is_none());

    // The page holds everything, and text cannot break out of its data.
    let (status, page) = http(&url, "GET", "", "").await;
    assert_eq!(status, 200);
    assert!(page.contains("calm walk") && page.contains("\"type\":\"motion\"") && !page.contains("__DATA__"));
    assert_eq!(page.matches("</script>").count(), 2);
    assert_eq!(
        std::fs::metadata(tmp.path().join("game").join(open["page_file"].as_str().unwrap()))
            .unwrap()
            .len(),
        page.len() as u64
    );

    // Nobody answered yet, and waiting ends on time.
    let r = ok(&mut c, "review_read", json!({"name": "first", "wait_s": 0.2})).await;
    assert_eq!((&r["done"], &r["rated"]), (&json!(false), &json!(0)), "{r}");

    // Wrong address, wrong item, wrong version.
    let wrong = url.replace("/r/", "/r/0");
    assert_eq!(http(&wrong, "GET", "", "").await.0, 404);
    assert_eq!(http(&wrong, "POST", "answers", r#"{"answers":[]}"#).await.0, 404);
    assert_eq!(
        http(&url, "POST", "answers", r#"{"answers":[{"item":"nope","rating":"good"}]}"#)
            .await
            .0,
        400
    );
    assert_eq!(
        http(&url, "POST", "answers", r#"{"answers":[{"item":"hop","pick":"C"}]}"#).await.0,
        400
    );

    for wrong in [
        r#"{"item":"hop","score":11}"#,
        r#"{"item":"hop","score":0}"#,
        r#"{"item":"hop","next_to_original":"same"}"#,
    ] {
        assert_eq!(http(&url, "POST", "answers", &format!("{{\"answers\":[{wrong}]}}")).await.0, 400);
    }

    let said = json!({"by": "", "answers": [
        {"item": "pickup", "score": 9, "tags": ["love it"], "note": ""},
        {"item": "walk", "rating": "bad", "tags": ["feet slide", "made up"], "note": "like on ice"},
        {"item": "hop", "score": 7, "tags": ["love it"], "note": "", "pick": "airy"},
    ]});
    assert_eq!(http(&url, "POST", "answers", &said.to_string()).await.0, 200);
    let (_, mine) = http(&url, "GET", "answers?by=", "").await;
    let mine: Value = serde_json::from_str(&mine).unwrap();
    assert_eq!(mine["answers"]["walk"]["note"], "like on ice");

    // The agent waits; the last answer ends the wait.
    let late = url.clone();
    let answer = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        http(
            &late,
            "POST",
            "answers",
            r#"{"answers":[{"item":"copy","score":10,"next_to_original":"different"}]}"#,
        )
        .await
    });
    let began = std::time::Instant::now();
    let r = ok(&mut c, "review_read", json!({"name": "first", "wait_s": 45})).await;
    assert!(began.elapsed().as_secs() < 30);
    assert_eq!(answer.await.unwrap().0, 200);
    assert_eq!(r["done"], true, "{r}");
    assert_eq!(r["items"][0]["verdict"], "bad", "bad first: {r}");
    let walk = item(&r, "walk");
    assert_eq!(walk["kind"], "animation");
    assert_eq!(walk["do_next"].as_array().unwrap().len(), 1, "{walk}");
    assert!(walk["do_next"][0].as_str().unwrap().starts_with("feet slide: "));
    assert_eq!(walk["changed_since"], false);
    assert_eq!(item(&r, "hop")["said"][0]["pick"], "airy");
    // A score stands for a rating; being unlike the original does not.
    assert_eq!(
        (&item(&r, "hop")["verdict"], &item(&r, "hop")["score"]),
        (&json!("okay"), &json!(7.0))
    );
    assert!(item(&r, "hop")["do_next"][0].as_str().unwrap().contains("every tag is praise"));
    assert_eq!(item(&r, "pickup")["verdict"], "good");
    assert_eq!(item(&r, "copy")["verdict"], "good");
    assert_eq!(item(&r, "copy")["said"][0]["next_to_original"], "different");
    assert!(r["summary"].as_str().unwrap().contains("8.7 of 10 on average"), "{r}");
    assert_eq!(item(&r, "hop")["shown"]["airy"]["sound"], "whoosh");
    assert!(item(&r, "pickup")["ears"]["overall"].as_f64().unwrap() > 0.0);
    assert!(r["summary"].as_str().unwrap().contains("4 of 4 items rated"), "{r}");

    // The sound changes: the old answer is about something else.
    ok(
        &mut c,
        "sound_write",
        json!({"name": "pickup", "overwrite": true, "source": "tempo 300\nvoice c = chip\nc: | (C5 G5) - - . |"}),
    )
    .await;
    let r = ok(&mut c, "review_read", json!({"name": "first"})).await;
    assert_eq!(item(&r, "pickup")["changed_since"], true);

    // None of the versions, and no reason: the agent is told not to guess.
    ok(
        &mut c,
        "review_rate",
        json!({"name": "first", "answers": [{"item": "hop", "rating": "bad", "pick": ""}]}),
    )
    .await;
    let r = ok(&mut c, "review_read", json!({"name": "first"})).await;
    let hop = item(&r, "hop");
    assert_eq!(hop["said"][0]["pick"], "");
    assert!(hop["do_next"][0].as_str().unwrap().starts_with("no reason given"), "{hop}");

    // Next round: the page and the results remember the last answer.
    let open = ok(
        &mut c,
        "review_open",
        json!({"name": "first", "items": [{"meant": "calm walk", "show": [{"rig": "player", "clip": "walk"}]}]}),
    )
    .await;
    assert_eq!(open["round"], 2);
    let (_, page) = http(open["url"].as_str().unwrap(), "GET", "", "").await;
    assert!(page.contains("like on ice"));

    // Two people disagree; one pasted the page's text, one said it.
    let pasted = "here you go: {\"review\":\"first\",\"round\":2,\"by\":\"Ana\",\"answers\":[{\"item\":\"walk\",\"rating\":\"good\",\"tags\":[\"smooth\"],\"note\":\"\"}]} thanks";
    ok(&mut c, "review_rate", json!({"name": "first", "pasted": pasted})).await;
    let r = ok(
        &mut c,
        "review_rate",
        json!({"name": "first", "by": "Ben", "answers": [{"item": "walk", "rating": "bad"}]}),
    )
    .await;
    let walk = item(&r, "walk");
    assert_eq!(walk["verdict"], "mixed");
    assert_eq!(walk["before"]["round"], 1);
    assert_eq!(walk["before"]["said"][0]["note"], "like on ice");

    let l = ok(&mut c, "review_list", json!({})).await;
    assert_eq!(l["reviews"][0]["rounds"], 2);
    let taste = &l["taste"]["animation"];
    assert_eq!((&taste["good"], &taste["bad"]), (&json!(1), &json!(2)), "{l}");
    assert_eq!(taste["praise"][0]["tag"], "smooth");
    assert_eq!(taste["notes"][0], "first/walk (bad): like on ice");

    // Shown again: the same address. And from the command line's side,
    // the newest review is found without a session.
    let again = ok(&mut c, "review_show", json!({"name": "first"})).await;
    assert_eq!(again["url"], open["url"]);
    let served = voxel_mcp::serve_review(&tmp.path().join("game"), None, None, false).await.unwrap();
    assert_eq!((served.name.as_str(), served.round, served.rated), ("first", 2, 1));
    assert_eq!(http(&served.url, "GET", "", "").await.0, 200);
}

/// Movements written in Kata are clips like any other, on the jointed
/// person too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kata_moves_can_be_judged() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    ok(
        &mut c,
        "motion_write",
        json!({"name": "my_kick", "source": "meant kick\nbase front_kick\nspeed 1.2"}),
    )
    .await;
    let open = ok(
        &mut c,
        "review_open",
        json!({"name": "moves", "items": [
            {"meant": "quick front kick", "show": [{"rig": "human", "clip": "my_kick"}]},
            {"meant": "a coin, beside the wrong original", "show": [{"sound": "coin"}], "original": {"sound": "land"}},
        ]}),
    )
    .await;
    let notes = open["notes"].to_string();
    assert!(notes.contains("like its original"), "{notes}");
    let page = std::fs::read_to_string(tmp.path().join("game").join(open["page_file"].as_str().unwrap())).unwrap();
    let from = page.find("{\"review\":").unwrap();
    let data: Value = serde_json::from_str(page[from..].split("</script>").next().unwrap()).unwrap();
    let m = &data["items"][0]["show"][0];
    let (parts, frames) = (m["parts"].as_array().unwrap().len(), m["frames"].as_u64().unwrap() as usize);
    assert!(parts >= 15 && frames > 10, "{parts} parts, {frames} frames");
    assert_eq!(m["poses"].as_array().unwrap().len(), parts * frames * 7);
    let r = ok(&mut c, "review_read", json!({"name": "moves"})).await;
    assert_eq!(item(&r, "my_kick")["changed_since"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mistakes_are_named() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    for (items, field) in [
        (json!([]), "items"),
        (json!([{"meant": " ", "show": [{"sound": "coin"}]}]), "items[0].meant"),
        (json!([{"meant": "x", "show": []}]), "items[0].show"),
        (json!([{"meant": "x", "show": [{}]}]), "items[0].show[0]"),
        (json!([{"meant": "x", "show": [{"sound": "nope"}]}]), "items[0].show[0].sound"),
        (
            json!([{"meant": "x", "show": [{"rig": "player", "clip": "moonwalk"}]}]),
            "items[0].show[0].clip",
        ),
        (
            json!([{"meant": "x", "show": [{"rig": "player", "clip": "walk"}, {"sound": "coin"}]}]),
            "items[0].show",
        ),
        (
            json!([{"meant": "x", "show": [{"sound": "coin"}]}, {"meant": "y", "show": [{"sound": "coin"}]}]),
            "items[1].id",
        ),
        (
            json!([{"id": "x", "meant": "x", "show": [{"file": "../../secret.wav"}]}]),
            "items[0].show[0].file",
        ),
    ] {
        let e = refused(&mut c, "review_open", json!({"name": "r", "items": items})).await;
        assert!(e.contains(&format!("\"{field}\"")) || e.contains(field), "{field}: {e}");
    }
    // Nothing was left behind.
    assert_eq!(ok(&mut c, "review_list", json!({})).await["reviews"], json!([]));
    let e = refused(&mut c, "review_read", json!({"name": "r"})).await;
    assert!(e.contains("review_open"), "{e}");
    ok(
        &mut c,
        "review_open",
        json!({"name": "r", "items": [{"meant": "x", "show": [{"sound": "coin"}]}]}),
    )
    .await;
    let e = refused(&mut c, "review_rate", json!({"name": "r", "pasted": "it was fine"})).await;
    assert!(e.contains("no answers in this text"), "{e}");
}
