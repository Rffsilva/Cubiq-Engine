//! Dev team issue #149: saving a screen warns about letters the game's
//! fonts lack, and a project's own fonts are found.

use serde_json::json;
use voxel_api::{Session, SessionConfig};

#[test]
fn saving_a_screen_names_letters_without_a_font() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    let layout: voxel_ui::Layout = serde_json::from_value(json!({
        "elements": [
            {"id": "keys", "kind": "text", "size": [600, 60], "text": "← → ↑ ↓ ✓ ▲ ▼ ◆ ●"},
            {"id": "crab", "kind": "text", "size": [600, 60], "text": "{who} wins"}
        ],
        "preview": {"who": "🦀"}
    }))
    .unwrap();
    let info = s.ui_save("hud", &layout).unwrap();
    assert_eq!(info.warnings.len(), 1, "{:?}", info.warnings);
    let w = &info.warnings[0];
    assert!(w.contains("'crab': 🦀 (U+1F980)") && !w.contains("'keys'"), "{w}");

    let fonts = d.path().join("g/assets/fonts");
    std::fs::create_dir_all(&fonts).unwrap();
    std::fs::write(fonts.join("broken.ttf"), b"not a font").unwrap();
    std::fs::write(fonts.join("own.ttf"), voxel_ui::fonts::SYMBOLS).unwrap();
    assert_eq!(s.project_fonts().len(), 1);
}
