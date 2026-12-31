//! The starter library over MCP: find ready-made props, characters,
//! sounds and effects, look at them, and copy them into the game.

use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use voxel_api::render::DebugView;
use voxel_api::session::library::{LibraryAdd, LibraryAdded, LibraryList, LibrarySearch};
use voxel_api::{ApiError, ErrorCode};
use voxel_library::Kind;

use crate::image as im;
use crate::render_tools::{Rendered, image_result, size};
use crate::sound_tools::{Heard, keep};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LibraryPreviewArgs {
    /// A library item: a prop or character (pictures from four sides) or
    /// a sound (waveform picture and a WAV to play).
    pub name: String,
    #[serde(default)]
    pub view: DebugView,
    #[serde(default = "tile_w")]
    pub tile_width: u32,
    #[serde(default = "tile_h")]
    pub tile_height: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LibraryIconArgs {
    /// Library items to draw (1 to 48), any kinds.
    pub names: Vec<String>,
    /// Icon edge in pixels, 16 to 512 (default 128).
    #[serde(default = "icon_size")]
    pub size: u32,
    /// Also save each icon as assets/icons/<name>.png in the game (for an
    /// inventory, a shop screen or a menu).
    #[serde(default)]
    pub save: bool,
}

fn icon_size() -> u32 {
    128
}

#[derive(Debug, serde::Serialize, JsonSchema)]
pub struct IconMade {
    pub name: String,
    pub kind: String,
    /// Project-relative PNG, when saved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, serde::Serialize, JsonSchema)]
pub struct LibraryIcons {
    pub icons: Vec<IconMade>,
    pub notes: Vec<String>,
}

/// An icon on the sheet's background with its name below.
fn icon_tile(icon: &voxel_api::library_icon::LibraryIcon) -> voxel_api::render::Image {
    let n = icon.size;
    let bg = [24u8, 24, 28];
    let mut t = im::blank(n, n + 14, bg);
    for (i, px) in icon.rgba.as_chunks::<4>().0.iter().enumerate() {
        let a = px[3] as u32;
        let o = i * 4;
        for c in 0..3 {
            t.rgba[o + c] = ((px[c] as u32 * a + bg[c] as u32 * (255 - a)) / 255) as u8;
        }
    }
    let mut name = icon.name.clone();
    while im::text_width(&name, 1) > n as i32 - 4 && name.len() > 3 {
        name.pop();
    }
    im::text(&mut t, 2, n as i32 + 3, &name, 1, [230, 230, 230]);
    t
}

fn tile_w() -> u32 {
    384
}
fn tile_h() -> u32 {
    288
}

#[tool_router(router = library_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Icons of starter-library items, the same ones the editor's library shows: the item's own picture on a rounded tile with a kind badge in the corner (props amber with a cube, characters blue with a head, sounds purple with a speaker over the sound's waveform, effects red with a sparkle over a burst of the effect's colours). Returns one sheet of the icons with their names. save: true also writes each as assets/icons/<name>.png in the game, ready for an inventory or shop screen. Example: {\"names\": [\"chest\", \"knight\", \"bell\"], \"size\": 96}.",
        output_schema = schema_for_output::<LibraryIcons>()
    )]
    async fn library_icon(&self, ct: CancellationToken, Parameters(a): Parameters<LibraryIconArgs>) -> Result<CallToolResult, ToolError> {
        if a.names.is_empty() || a.names.len() > 48 {
            return Err(ToolError(ApiError::invalid("names", "give 1 to 48 library item names")));
        }
        let Json((sheet, data)): Json<(voxel_api::render::Image, LibraryIcons)> = self
            .run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
                let mut tiles = Vec::new();
                let mut icons = Vec::new();
                let mut notes = Vec::new();
                let dir = if a.save {
                    Some(s.project_root()?.join("assets").join("icons"))
                } else {
                    None
                };
                for name in &a.names {
                    let icon = s.library_icon(name, a.size)?;
                    let mut path = None;
                    if let Some(dir) = &dir {
                        std::fs::create_dir_all(dir).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", dir.display())))?;
                        let img = voxel_api::render::Image {
                            width: icon.size,
                            height: icon.size,
                            rgba: icon.rgba.clone(),
                        };
                        let file = dir.join(format!("{}.png", icon.name));
                        std::fs::write(&file, im::encode_png(&img)?)
                            .map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", file.display())))?;
                        path = Some(format!("assets/icons/{}.png", icon.name));
                    }
                    tiles.push((icon_tile(&icon), String::new()));
                    icons.push(IconMade {
                        name: icon.name.clone(),
                        kind: icon.kind.name().to_string(),
                        path,
                    });
                }
                if a.save {
                    notes.push(format!(
                        "saved {} icons in assets/icons/ (PNG with see-through corners)",
                        icons.len()
                    ));
                }
                let sheet = im::contact_sheet(&tiles, im::sheet_columns(tiles.len()));
                Ok((sheet, LibraryIcons { icons, notes }))
            })
            .await?;
        image_result(&sheet, &data)
    }

    #[tool(
        description = "The engine's starter library: about 100 ready-made, free-to-use items for a fantasy village and the nature around it: props (crates, barrels, furniture, fences, lamp posts, a well, a cottage, a watchtower, trees, rocks, flowers, coins, gems, potions, swords), characters with walk/run clips (villagers, knight, guard, wizard, skeleton, wolf, dog, pig, sheep, cow, chicken, slime), sounds (doors, bells, UI, combat, magic, ambience loops, animals) and particle effects (fire, smoke, magic, rain, snow, fireflies). Filter by kind (prop, character, sound, effect), a tag, or words. Each item says whether the game already has it. Use library_add to copy items into the game.",
        annotations(read_only_hint = true)
    )]
    async fn library_list(&self, ct: CancellationToken, Parameters(a): Parameters<LibrarySearch>) -> Result<Json<LibraryList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.library_list(&a)).await
    }

    #[tool(
        description = "Copy starter-library items into the game, by name (up to 100 at once): a prop becomes a prefab (stamp it with the edit tool, scatter it, or use it as a prop entity's model), a character becomes a rig plus one prefab per part (give an entity that rig; idle/walk/run play by themselves, plus an action clip such as wave, attack, cast or eat), a sound becomes a project sound (game.sound), an effect a project effect (game.effect). Library colours become project materials named lib_* (recolour them with material_define). Items the game already has are skipped unless overwrite is true. The copies are the game's own files: later engine updates never change them."
    )]
    async fn library_add(&self, ct: CancellationToken, Parameters(a): Parameters<LibraryAdd>) -> Result<Json<LibraryAdded>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.library_add(&a)).await
    }

    #[tool(
        description = "Look at a starter-library item before adding it, without changing the game: a prop or character from four sides on grass (characters in their rest pose; 3 cm items drawn twice life size), or a sound as a waveform + spectrogram picture with loudness numbers and a WAV to play. For an effect, library_add it and use effect_preview.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<Rendered>()
    )]
    async fn library_preview(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<LibraryPreviewArgs>,
    ) -> Result<CallToolResult, ToolError> {
        let kind = voxel_library::find(&a.name).map(|e| e.kind);
        if kind == Some(Kind::Sound) {
            let name = a.name.clone();
            let Json((img, data)): Json<(voxel_api::render::Image, Heard)> = self
                .run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
                    let mono = voxel_library::sound(&name).ok_or_else(|| ApiError::internal("library sound"))?;
                    let stereo: Vec<f32> = mono.iter().flat_map(|x| [*x * 0.8, *x * 0.8]).collect();
                    let e = voxel_library::find(&name).expect("found above");
                    keep(
                        s,
                        &format!("library-{name}"),
                        &stereo,
                        vec![format!("starter library sound '{name}': {}", e.description)],
                    )
                })
                .await?;
            return image_result(&img, &data);
        }
        let go = async {
            let (tw, th) = (size("tile_width", a.tile_width)?, size("tile_height", a.tile_height)?);
            let name = a.name.clone();
            let pic = self.session_call(move |s| s.library_picture(&name)).await?;
            let ext = pic.model.size().as_dvec3() * pic.voxel_size;
            let mut notes = vec![format!(
                "{} ({}) is {:.2} x {:.2} x {:.2} m; it faces +x",
                a.name,
                pic.kind.name(),
                ext.x,
                ext.y,
                ext.z
            )];
            let scale = voxel_api::limits::VOXEL / pic.voxel_size;
            if scale > 1.01 {
                notes.push(format!("drawn {scale:.0}x life size so its fine voxels show"));
            }
            notes.push(format!("library_add {{\"names\": [\"{}\"]}} copies it into the game", a.name));
            self.model_sheet(
                ct,
                pic.model,
                pic.palette,
                &format!("library-{}", a.name),
                a.view,
                (tw, th),
                None,
                notes,
            )
            .await
        };
        let (img, data) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }
}

#[tool_router(router = pack_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Import a whole free art or sound pack at once: unzip it into the project (e.g. assets/import/<pack>) and give the folder. Every MagicaVoxel .vox becomes a prefab (whole scene, or separate_objects), every .glb/.gltf/.obj a voxelized prefab (one per model: duplicates in other formats are skipped), every .wav/.ogg a sound; names are <prefix>_<file name>. The licence is read from the pack's LICENSE/readme files (or pass licence): CC0 and CC-BY are accepted and the credit is written to assets/credits.toml and CREDITS.md automatically (CC-BY needs an author, found in the file or passed). Any other licence (non-commercial, share-alike, unknown) stops the import: ask the person, and only if they confirm pass confirmed_by_person: true. Start with dry_run: true to see the licence found and what would be made. FBX, Blender and MP3 files are listed as not supported."
    )]
    async fn pack_import(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<voxel_api::packs::PackImport>,
    ) -> Result<Json<voxel_api::packs::PackReport>, ToolError> {
        self.run(ct, std::time::Duration::from_secs(1800), move |s, _, _| s.pack_import(&a))
            .await
    }

    #[tool(
        description = "The game's credits: every pack or file it uses that needs (or deserves) a credit, with licence, author and source, and the CREDITS.md text that ships with the game. Put that text on a credits screen: CC-BY assets require players to see the credit.",
        annotations(read_only_hint = true)
    )]
    async fn credits_list(&self, ct: CancellationToken) -> Result<Json<voxel_api::packs::CreditsList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.credits_list()).await
    }

    #[tool(
        description = "Add a credit by hand, for an asset imported on its own (prefab_import_vox, prefab_import_mesh, sound_import) from a free source: pack or file name, licence (CC0, CC-BY or the licence's name), author, source page and the game's items made from it. CC-BY needs an author; other licences need confirmed_by_person after asking the person. Rewrites CREDITS.md."
    )]
    async fn credits_add(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<voxel_api::packs::CreditAdd>,
    ) -> Result<Json<voxel_api::packs::CreditsList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.credits_add(&a)).await
    }

    #[tool(
        description = "Clean up what the game no longer uses: project materials that no world, prefab, script, rig or settings file uses, and model files (assets/models) that no prefab or world refers to. Without apply it only lists them; look at the list, then call it again with apply: true. Everything that can still come back counts as used: undone edits, checkpoints and deleted worlds. Put materials you want for later, or that a script names from pieces (\"lava_\"..n), in keep. model_write tidies up after itself, so this is for drafts dropped and projects from before. A project close to the 3840 materials it can have: share: true also merges the colours of Clay models that look nearly the same."
    )]
    async fn project_clean(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<voxel_api::clean::Clean>,
    ) -> Result<Json<voxel_api::clean::Cleaned>, ToolError> {
        self.run(ct, std::time::Duration::from_secs(600), move |s, _, _| s.project_clean(&a))
            .await
    }

    #[tool(
        description = "Put two git branches of a game together where both made materials (every new model does): both gave the next free numbers to different ones, and stored models hold numbers. Run git merge first (or cherry-pick, or rebase); a conflict in materials.toml is fine and is settled here, for other files take one side whole. Then call this, before or after committing the merge: this branch keeps its numbers, the other's clashing materials get free ones, and its prefabs and worlds are saved again with them. Safe to call twice. Works on a project that does not open because of the merge: give its folder in path. theirs and ours (commits, branches or folders) are only needed when git is not in or just past a merge.",
        annotations(idempotent_hint = true)
    )]
    async fn project_merge(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<voxel_api::merge::Merge>,
    ) -> Result<Json<voxel_api::merge::Merged>, ToolError> {
        self.run(ct, std::time::Duration::from_secs(600), move |s, _, _| s.project_merge(&a))
            .await
    }
}
