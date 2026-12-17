//! Library workspace: the project's prefabs (pick one to stamp it, make
//! one from the selection, import .vox / glTF / GLB / OBJ files) and the
//! saved camera bookmarks of the open world.
//!
//! Every button here runs the same session command an agent runs over MCP
//! (`prefab_from_region`, `prefab_import_vox`, `prefab_import_mesh`,
//! `bookmark_save`), so nothing is editor-only.

use std::path::Path;

use voxel_api::mesh_import::{MeshImport, MeshUp};
use voxel_api::prefabs::PrefabInfo;
use voxel_api::render::CameraPose;
use voxel_egui::egui;

use super::tools::{StampState, Tool};
use super::{Action, EditorState};

/// Where the import list looks, inside the project.
pub const IMPORT_DIR: &str = "assets/import";
const IMPORTABLE: [&str; 4] = ["vox", "gltf", "glb", "obj"];

pub struct LibraryState {
    pub prefabs: Vec<PrefabInfo>,
    /// Files under assets/import, relative to the project.
    pub files: Vec<String>,
    pub bookmarks: Vec<(String, CameraPose)>,
    /// The library needs reloading from the session.
    pub dirty: bool,
    /// When it was last reloaded; it reloads every few seconds while the
    /// tab is open, since agents and the file system change it too.
    pub loaded_at: Option<std::time::Instant>,
    pub copy_name: String,
    pub copy_trim: bool,
    pub import: ImportForm,
    pub bookmark_name: String,
    /// Prefab waiting for a second click on Delete.
    pub confirm_delete: Option<String>,
}

impl LibraryState {
    pub fn needs_reload(&self, visible: bool) -> bool {
        self.dirty || (visible && self.loaded_at.is_none_or(|t| t.elapsed().as_secs_f64() > 2.0))
    }
}

pub struct ImportForm {
    pub path: String,
    pub name: String,
    /// Keep the file's own size (metres) instead of `size_m`.
    pub keep_size: bool,
    pub size_m: f64,
    pub up_z: bool,
    pub solid: bool,
    /// Replace a prefab of the same name.
    pub overwrite: bool,
}

impl Default for LibraryState {
    fn default() -> Self {
        Self {
            prefabs: Vec::new(),
            files: Vec::new(),
            bookmarks: Vec::new(),
            dirty: true,
            loaded_at: None,
            copy_name: "my-prefab".into(),
            copy_trim: true,
            import: ImportForm {
                path: String::new(),
                name: String::new(),
                keep_size: false,
                size_m: 2.0,
                up_z: false,
                solid: true,
                overwrite: false,
            },
            bookmark_name: "view-1".into(),
            confirm_delete: None,
        }
    }
}

/// Importable files under `<root>/assets/import`, relative to the root.
pub fn scan_imports(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.join(IMPORT_DIR)];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if out.len() < 500 {
                    stack.push(p);
                }
            } else if p
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| IMPORTABLE.contains(&x.to_ascii_lowercase().as_str()))
                && let Ok(rel) = p.strip_prefix(root)
            {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out
}

/// A prefab name from a file name: lowercase letters, digits and dashes.
pub fn name_from_path(path: &str) -> String {
    let stem = Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or("import");
    let mut n: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    while n.contains("--") {
        n = n.replace("--", "-");
    }
    let n = n.trim_matches('-').to_string();
    if n.is_empty() { "import".into() } else { n }
}

/// The action for the import form: .vox keeps its own voxel size; meshes
/// are voxelized.
pub fn import_action(f: &ImportForm) -> Action {
    if f.path.to_ascii_lowercase().ends_with(".vox") {
        Action::ImportVox {
            name: f.name.clone(),
            path: f.path.clone(),
            overwrite: f.overwrite,
        }
    } else {
        Action::ImportMesh(MeshImport {
            name: f.name.clone(),
            path: f.path.clone(),
            size_m: (!f.keep_size).then_some(f.size_m),
            up: if f.up_z { MeshUp::Z } else { MeshUp::Y },
            solid: f.solid,
            exact_colours: true,
            max_colours: 16,
            description: String::new(),
            overwrite: f.overwrite,
        })
    }
}

/// Rotation, mirror and carve-air controls, shared with the Build tab.
pub fn stamp_options(ui: &mut egui::Ui, s: &mut StampState) {
    ui.horizontal(|ui| {
        ui.label("Turn");
        for r in [0u16, 90, 180, 270] {
            ui.selectable_value(&mut s.rotation, r, format!("{r}"));
        }
    });
    ui.checkbox(&mut s.mirror, "Mirror");
    ui.checkbox(&mut s.carve_air, "Carve air")
        .on_hover_text("Also clear the world where the prefab is empty (cut a doorway into a hill)");
}

pub fn ui(ui: &mut egui::Ui, st: &mut EditorState) {
    let mut actions = Vec::new();
    let lib = &mut st.library;
    let tools = &mut st.tools;

    ui.horizontal(|ui| {
        ui.heading("Prefabs");
        if ui.small_button("Refresh").clicked() {
            actions.push(Action::RefreshLibrary);
        }
    });
    if lib.prefabs.is_empty() {
        ui.weak("No prefabs yet. Select something you built and save it below, or import a file.");
    }
    egui::ScrollArea::vertical().id_salt("prefabs").max_height(220.0).show(ui, |ui| {
        for p in &lib.prefabs {
            let picked = tools.tool == Tool::Stamp && tools.stamp.prefab.as_ref().is_some_and(|(n, _)| n == &p.name);
            ui.horizontal(|ui| {
                let fine = if p.detail > 1 { "  (fine)" } else { "" };
                let label = format!("{}   {:.1} x {:.1} x {:.1} m{fine}", p.name, p.size_m[0], p.size_m[1], p.size_m[2]);
                let tip = if p.description.is_empty() {
                    p.source.clone()
                } else {
                    format!("{}\n{}", p.description, p.source)
                };
                if ui.selectable_label(picked, label).on_hover_text(tip).clicked() {
                    tools.stamp.prefab = Some((p.name.clone(), p.size_m));
                    tools.tool = Tool::Stamp;
                }
                if ui
                    .small_button("Edit")
                    .on_hover_text("Open it in its own workshop world to change it")
                    .clicked()
                {
                    actions.push(Action::WorkshopOpen(voxel_api::session::workshop::WorkshopOpen {
                        prefab: p.name.clone(),
                        ..Default::default()
                    }));
                }
                let confirm = lib.confirm_delete.as_deref() == Some(&p.name);
                if ui
                    .small_button(if confirm { "Delete?" } else { "x" })
                    .on_hover_text("Delete the prefab. Copies already placed stay.")
                    .clicked()
                {
                    if confirm {
                        actions.push(Action::PrefabDelete(p.name.clone()));
                        lib.confirm_delete = None;
                    } else {
                        lib.confirm_delete = Some(p.name.clone());
                    }
                }
            });
        }
    });
    if tools.tool == Tool::Stamp {
        stamp_options(ui, &mut tools.stamp);
        ui.weak("Click in the world to place. R turns.");
    }

    ui.separator();
    ui.label("Save the selection as a prefab");
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut lib.copy_name).desired_width(140.0));
        ui.checkbox(&mut lib.copy_trim, "Trim")
            .on_hover_text("Shrink the box to the solid voxels");
    });
    let sel = tools.selection;
    if ui
        .add_enabled(sel.is_some(), egui::Button::new("Save selection"))
        .on_disabled_hover_text("Select a box first (Select tool, V)")
        .clicked()
        && let Some((lo, hi)) = sel
    {
        actions.push(Action::PrefabFromRegion {
            name: lib.copy_name.trim().to_string(),
            min: lo.to_array(),
            max: hi.to_array(),
            trim: lib.copy_trim,
        });
    }

    ui.separator();
    ui.label("Import a model");
    ui.weak(format!(
        "Put .vox, .gltf, .glb or .obj files in the project's {IMPORT_DIR}/ folder."
    ));
    egui::ScrollArea::vertical().id_salt("imports").max_height(120.0).show(ui, |ui| {
        for f in &lib.files {
            if ui.selectable_label(lib.import.path == *f, f).clicked() {
                lib.import.path = f.clone();
                lib.import.name = name_from_path(f);
            }
        }
    });
    let f = &mut lib.import;
    ui.horizontal(|ui| {
        ui.label("Name");
        ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(140.0));
    });
    if !f.path.to_ascii_lowercase().ends_with(".vox") {
        ui.horizontal(|ui| {
            ui.add_enabled(
                !f.keep_size,
                egui::Slider::new(&mut f.size_m, 0.25..=64.0)
                    .logarithmic(true)
                    .text("longest side m"),
            );
        });
        ui.checkbox(&mut f.keep_size, "Keep the file's size (metres)");
        ui.checkbox(&mut f.up_z, "Z is up (Blender without axis conversion)");
        ui.checkbox(&mut f.solid, "Solid")
            .on_hover_text("Fill the inside; turn off for open shells");
    }
    ui.checkbox(&mut f.overwrite, "Replace a prefab with this name")
        .on_hover_text("Copies already placed keep their old voxels");
    if ui
        .add_enabled(!f.path.is_empty() && !f.name.trim().is_empty(), egui::Button::new("Import"))
        .clicked()
    {
        actions.push(import_action(f));
    }

    ui.separator();
    ui.label("Camera bookmarks (this world)");
    for (name, pose) in &lib.bookmarks {
        if ui
            .button(name)
            .on_hover_text(format!(
                "[{:.1}, {:.1}, {:.1}]",
                pose.position[0], pose.position[1], pose.position[2]
            ))
            .clicked()
        {
            actions.push(Action::SetCamera(*pose));
        }
    }
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut lib.bookmark_name).desired_width(140.0));
        if ui.button("Save view").clicked() {
            actions.push(Action::BookmarkSave(lib.bookmark_name.trim().to_string()));
        }
    });
    st.actions.extend(actions);
    ui.separator();
    super::workshop::new_model_form(ui, st);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_paths() {
        assert_eq!(name_from_path("assets/import/Old Oak_tree.glb"), "old-oak-tree");
        assert_eq!(name_from_path("assets/import/__.obj"), "import");
    }

    #[test]
    fn scans_importable_files() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join(IMPORT_DIR).join("trees");
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["oak.GLB", "notes.txt", "pine.obj"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        std::fs::write(d.path().join(IMPORT_DIR).join("hut.vox"), b"x").unwrap();
        assert_eq!(
            scan_imports(d.path()),
            [
                "assets/import/hut.vox",
                "assets/import/trees/oak.GLB",
                "assets/import/trees/pine.obj"
            ]
        );
    }

    #[test]
    fn vox_and_meshes_import_differently() {
        let mut f = LibraryState::default().import;
        f.path = "assets/import/a.vox".into();
        assert!(matches!(import_action(&f), Action::ImportVox { .. }));
        f.path = "assets/import/a.glb".into();
        f.keep_size = true;
        match import_action(&f) {
            Action::ImportMesh(m) => assert_eq!(m.size_m, None),
            _ => panic!(),
        }
    }
}
