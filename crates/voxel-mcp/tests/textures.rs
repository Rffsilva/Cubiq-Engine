//! Grain, the surface texture language, over MCP: write, see, use, share.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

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

async fn start(dir: &std::path::Path) -> InProcess {
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(dir.to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;
    c
}

async fn surface(c: &mut InProcess, name: &str) -> Value {
    let l = ok(c, "material_list", json!({})).await;
    let all = l["materials"].as_array().unwrap();
    all.iter().find(|m| m["name"] == name).unwrap()["surface"].clone()
}

const MUD: &str = "texture mud \"cracked mud\"\nsize 1\nbase #7a5a3c\ncells cell=0.2 gap=0.1 height=0.01 low=0.6\n";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_texture_from_text_goes_on_materials_and_is_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    let lang = ok(&mut c, "texture_language", json!({})).await;
    assert!(lang["reference"].as_str().unwrap().contains("`bricks`"));

    // A mistake names its line and saves nothing.
    let e = refused(
        &mut c,
        "texture_write",
        json!({"name": "mud", "source": "texture mud\nsize 1\nbrikcs cell=1\n"}),
    )
    .await;
    assert!(e.contains('3') && e.contains("bricks"), "{e}");
    let file = tmp.path().join("game/assets/textures/mud.grain");
    assert!(!file.exists());

    let w = ok(&mut c, "texture_write", json!({"name": "mud", "source": MUD})).await;
    assert!(file.exists());
    assert!(w["report"]["relief_mm"].as_f64().unwrap() > 1.0, "{w}");
    assert!(tmp.path().join("game").join(w["picture"].as_str().unwrap()).exists());
    refused(&mut c, "texture_write", json!({"name": "mud", "source": MUD})).await;
    refused(&mut c, "texture_write", json!({"name": "bark", "source": MUD, "overwrite": true})).await;

    ok(&mut c, "material_define", json!({"name": "hide_a", "color": "#803020"})).await;
    let made = json!({"name": "hide_b", "color": "#702818", "surface": {"texture": "leather", "round": 1}});
    ok(&mut c, "material_define", made).await;
    let t = ok(
        &mut c,
        "material_texture",
        json!({"materials": ["hide_*", "dirt"], "texture": "mud", "size": 0.5}),
    )
    .await;
    assert_eq!(t["materials"].as_array().unwrap().len(), 3);
    // What was not named stays: hide_b is still round.
    assert_eq!(
        surface(&mut c, "hide_b").await,
        json!({"texture": "mud", "size": 0.5, "relief": 1.0, "round": 1.0})
    );
    // Changing the colour keeps the texture.
    ok(&mut c, "material_define", json!({"name": "hide_a", "color": "#904030"})).await;
    assert_eq!(surface(&mut c, "hide_a").await["texture"], "mud");

    let t = ok(&mut c, "material_texture", json!({"materials": ["hide_*", "!hide_a"], "relief": 2})).await;
    assert_eq!(t["materials"].as_array().unwrap().len(), 1);
    let e = refused(&mut c, "material_texture", json!({"materials": ["rock"], "texture": "mudd"})).await;
    assert!(e.contains("mud"), "{e}");
    refused(&mut c, "material_texture", json!({"materials": ["nothing_*"], "texture": "mud"})).await;
    refused(&mut c, "material_texture", json!({"materials": ["rock"], "relief": 40})).await;
    let e = refused(&mut c, "texture_delete", json!({"name": "mud"})).await;
    assert!(e.contains("hide_a") && e.contains("dirt"), "{e}");

    // It all comes back after closing.
    ok(&mut c, "project_close", json!({})).await;
    ok(&mut c, "project_open", json!({"path": "game"})).await;
    assert_eq!(surface(&mut c, "dirt").await["texture"], "mud");
    let l = ok(&mut c, "texture_list", json!({})).await;
    assert_eq!(l["textures"][0]["name"], "mud");
    assert_eq!(l["textures"][0]["used_by"].as_array().unwrap().len(), 3);

    ok(
        &mut c,
        "material_texture",
        json!({"materials": ["hide_*", "dirt"], "texture": "none"}),
    )
    .await;
    ok(&mut c, "texture_delete", json!({"name": "mud"})).await;
    assert!(!file.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_texture_from_a_picture_keeps_the_picture_with_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    let game = tmp.path().join("game");
    std::fs::create_dir_all(game.join("refs")).unwrap();
    let img = image::RgbImage::from_fn(32, 32, |x, y| image::Rgb([(x * 8) as u8, (y * 8) as u8, 90]));
    img.save(game.join("refs/wall.png")).unwrap();
    img.save(tmp.path().join("secret.png")).unwrap();

    let source = "texture mural\nsize 2\npicture file=refs/wall.png\n";
    ok(&mut c, "texture_write", json!({"name": "mural", "source": source})).await;
    assert!(game.join("assets/textures/mural_1.png").exists());
    // The text now names the kept copy, so it still works without the first.
    std::fs::remove_file(game.join("refs/wall.png")).unwrap();
    ok(&mut c, "texture_look", json!({"name": "mural"})).await;
    let t = ok(&mut c, "texture_source", json!({"name": "mural"})).await;
    assert!(t["source"].as_str().unwrap().contains("mural_1.png"), "{t}");

    // Nothing outside the project is read.
    let out = "texture x\nsize 2\npicture file=../secret.png\n";
    let e = refused(&mut c, "texture_look", json!({"source": out})).await;
    assert!(e.contains("outside"), "{e}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clay_model_wears_the_surfaces_it_names() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    let source = "model doll\nstyle painted\ncolor hide #a04030 surface=leather\ncolor steel #9a9aa7 metal=1\n\
                  ball r=0.3 at=0,0.3,0 color=hide\nbox size=0.1,0.8,0.1 at=0.45,0.4,0 color=steel\n";
    ok(&mut c, "model_write", json!({"name": "doll", "source": source})).await;
    let kinds = |l: &Value| {
        let all = l["materials"].as_array().unwrap().clone();
        let mine = all.into_iter().filter(|m| m["name"].as_str().unwrap().starts_with("doll_"));
        mine.map(|m| (m["metal"] == true, m["surface"].clone())).collect::<Vec<_>>()
    };
    let first = kinds(&ok(&mut c, "material_list", json!({})).await);
    assert!(first.iter().any(|k| !k.0 && k.1["texture"] == "leather"), "{first:?}");
    assert!(first.iter().any(|k| k.0 && k.1["texture"].is_null()), "{first:?}");
    assert!(first.iter().all(|k| k.1["round"] == 1.0), "{first:?}");

    // A texture chosen by hand stays when the model is written again.
    ok(&mut c, "material_texture", json!({"materials": ["doll_*"], "texture": "scales"})).await;
    ok(&mut c, "model_write", json!({"name": "doll", "source": source, "overwrite": true})).await;
    let again = kinds(&ok(&mut c, "material_list", json!({})).await);
    assert_eq!(again.len(), first.len());
    assert!(again.iter().all(|k| k.1["texture"] == "scales"), "{again:?}");
}
