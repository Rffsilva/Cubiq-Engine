//! Glass, the engine's language for game screens, over MCP: write a HUD or
//! a menu as text, start from a ready one, see it as players will, and read
//! what would make it hard to use.

use std::collections::BTreeMap;

use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::render::{CameraSpec, Image, ViewRequest};
use voxel_api::session::screens::ScreenInfo;
use voxel_api::{ApiError, ApiResult, ErrorCode, Session};
use voxel_ui::Layout;
use voxel_ui::glass::lang::report::Note;
use voxel_ui::glass::lang::{self as glass, Fault};

use crate::render_tools::{Rendered, image_result, rel, save, size};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

type Values = BTreeMap<String, serde_json::Value>;

/// Most pages one preview shows.
const PAGES: usize = 6;

#[derive(Debug, Serialize, JsonSchema)]
pub struct GlassEntry {
    pub name: String,
    pub about: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GlassLanguage {
    /// The whole language, with how to make a good screen (Markdown).
    pub reference: String,
    /// Ready looks (`look NAME` in a screen), the project's own first.
    pub looks: Vec<GlassEntry>,
    /// Ready screens to copy and change: read one with glass_get.
    pub screens: Vec<GlassEntry>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GlassGetArgs {
    /// A screen or look of the project, or a ready one.
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GlassText {
    pub name: String,
    /// "screen" or "look".
    pub kind: String,
    /// It is the project's own; otherwise it comes with the engine.
    pub own: bool,
    pub text: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct GlassSaveArgs {
    /// a-z, 0-9, '-', '_'.
    pub name: String,
    /// The Glass text of a screen, or of a look (its first line is `look
    /// NAME`)...
    #[serde(default)]
    pub text: String,
    /// ...or a ready screen to copy as it is.
    #[serde(default)]
    pub from: Option<String>,
    /// With `from`: the look it gets instead of its own.
    #[serde(default)]
    pub look: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GlassSaved {
    pub name: String,
    /// "screen" or "look".
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen: Option<ScreenInfo>,
    /// What to better: `bad` keeps players from reading or using it.
    pub notes: Vec<Note>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct GlassPreviewArgs {
    /// A saved or ready screen...
    #[serde(default)]
    pub name: Option<String>,
    /// ...or text to try without saving.
    #[serde(default)]
    pub text: Option<String>,
    /// Try it in another look.
    #[serde(default)]
    pub look: Option<String>,
    /// Pages to show, side by side (default: the first; ["*"]: every one).
    #[serde(default)]
    pub pages: Vec<String>,
    /// Values to fill in, over the screen's own `preview` values.
    #[serde(default)]
    pub values: Option<Values>,
    /// The id of the thing that has the focus (default: the one marked
    /// `first`).
    #[serde(default)]
    pub focus: Option<String>,
    /// Where the world is seen from. Default: a player's eyes at the first
    /// spawn point (or the ground at 0, 0), looking along +x.
    #[serde(default)]
    pub camera: Option<CameraSpec>,
    /// Leave the world out: a plain dark background, which is quicker.
    #[serde(default)]
    pub plain: bool,
    /// Pixels (default 1920 x 1080).
    #[serde(default = "w1920")]
    pub width: u32,
    #[serde(default = "h1080")]
    pub height: u32,
}

fn w1920() -> u32 {
    1920
}
fn h1080() -> u32 {
    1080
}

/// A thing of the screen as it stands.
#[derive(Debug, Serialize, JsonSchema)]
pub struct GlassThing {
    pub id: String,
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Left, top, width, height in pixels of its page's picture.
    pub rect: [i32; 4],
    /// Players can click it and reach it with the arrow keys.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub click: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub focus: bool,
}

#[derive(Serialize, JsonSchema)]
pub struct GlassPage {
    /// Empty for a screen without pages.
    pub page: String,
    pub things: Vec<GlassThing>,
}

#[derive(Serialize, JsonSchema)]
pub struct GlassPreview {
    #[serde(flatten)]
    pub rendered: Rendered,
    pub pages: Vec<GlassPage>,
    /// What to better, checked on every page and four window shapes: `bad`
    /// keeps players from reading or using it.
    pub notes: Vec<Note>,
}

/// A fault in a text as an error agents can act on.
fn wrong(e: Fault) -> ApiError {
    let out = ApiError::invalid("text", format!("line {}: {}", e.line, e.message));
    if e.hint.is_empty() { out } else { out.with_hint(e.hint) }
}

/// A saved or ready screen or look: (text, is a look, the project's own).
fn find(s: &Session, name: &str) -> ApiResult<(String, bool, bool)> {
    if let Some(t) = s.glass_text(name) {
        return Ok((t?, false, true));
    }
    if let Some(t) = s.screen_look(name) {
        return Ok((t, true, true));
    }
    if let Some(t) = glass::ready_screen(name) {
        return Ok((t.to_string(), false, false));
    }
    if let Some(t) = glass::builtin_look(name) {
        return Ok((t, true, false));
    }
    let hint = if s.ui_get(name).is_ok() {
        "it is a screen of elements: read it with screen_get"
    } else {
        "glass_language lists the ready screens and looks, screen_list the project's screens"
    };
    Err(ApiError::new(ErrorCode::NotFound, format!("no Glass screen or look '{name}'")).with_hint(hint))
}

/// The text with another look.
fn dressed(text: &str, look: Option<&str>) -> String {
    let Some(look) = look else { return text.to_string() };
    let mut done = false;
    let mut out: Vec<String> = text
        .lines()
        .map(|l| {
            if !done && l.starts_with("look ") {
                done = true;
                format!("look {look}")
            } else {
                l.to_string()
            }
        })
        .collect();
    if !done {
        let at = out.iter().position(|l| l.starts_with("glass ")).map_or(0, |i| i + 1);
        out.insert(at, format!("look {look}"));
    }
    out.join("\n") + "\n"
}

/// What the checker says about a screen that was read.
fn notes(l: &Layout, values: &Values) -> Vec<Note> {
    l.glass
        .as_ref()
        .map_or(vec![], |g| glass::report::check(&g.glass, &g.fonts.0, values))
}

impl VoxelServer {
    /// Pictures of the items screens want, drawn where the project is.
    /// Pictures scripts painted (`game.canvas`) come from `canvases`; a
    /// canvas a preview has not got is shown as a grey checker.
    pub(crate) async fn glass_icons(
        &self,
        layout: &Layout,
        values: &Values,
        canvases: &BTreeMap<String, voxel_net::canvas::Shown>,
    ) -> ApiResult<BTreeMap<String, Image>> {
        let want = layout.glass.as_ref().map_or(vec![], |g| g.pictures(values));
        if want.is_empty() {
            return Ok(BTreeMap::new());
        }
        let mut out = BTreeMap::new();
        let mut items = Vec::new();
        for n in want {
            match n.strip_prefix("canvas:") {
                Some(c) => {
                    let (width, height, rgba) = match canvases.get(c) {
                        Some(shown) => voxel_net::canvas::picture(shown),
                        None => voxel_net::canvas::picture(&voxel_net::canvas::checker()),
                    };
                    out.insert(n, Image { width, height, rgba });
                }
                None => items.push(n),
            }
        }
        if items.is_empty() {
            return Ok(out);
        }
        let found: BTreeMap<String, Image> = self
            .session_call(move |s| {
                Ok(items
                    .into_iter()
                    .filter_map(|n| Some((n.clone(), s.item_icon(&n, voxel_ui::glass::ICON).ok()?)))
                    .collect())
            })
            .await?;
        out.extend(found);
        Ok(out)
    }

    /// Draw a Glass screen over a picture.
    pub(crate) async fn glass_over(
        &self,
        img: &mut Image,
        layout: &Layout,
        values: &Values,
        game_time: f64,
        canvases: &BTreeMap<String, voxel_net::canvas::Shown>,
    ) -> ApiResult<()> {
        let icons = self.glass_icons(layout, values, canvases).await?;
        if let Some(g) = &layout.glass {
            let mut icon = |n: &str| icons.get(n).map(|i| (i.width, i.height, i.rgba.clone()));
            g.paint(&mut img.rgba, (img.width, img.height), values, game_time, &mut icon);
        }
        Ok(())
    }
}

#[tool_router(router = glass_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Glass, the engine's language for game screens (HUDs, menus, inventories, dialogue, shops, settings): the whole reference with how to make a good screen, the ready looks (styles) and the ready screens to copy. Read it once before writing a screen. Prefer Glass to screen_save: it lays things out by itself, has its own fonts, icons, looks, pages, focus and motion.",
        annotations(read_only_hint = true)
    )]
    async fn glass_language(&self, ct: CancellationToken) -> Result<Json<GlassLanguage>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| {
            let entry = |(name, about): (String, String)| GlassEntry { name, about };
            let ready = |l: &[(&str, &str)]| -> Vec<GlassEntry> {
                let of = |(n, t): &(&str, &str)| entry((n.to_string(), glass::about(t).to_string()));
                l.iter().map(of).collect()
            };
            let mut looks: Vec<GlassEntry> = s.screen_looks().into_iter().map(entry).collect();
            looks.extend(ready(glass::LOOKS));
            Ok(GlassLanguage {
                reference: glass::LANGUAGE.into(),
                looks,
                screens: ready(glass::SCREENS),
            })
        })
        .await
    }

    #[tool(
        description = "The text of a Glass screen or look: the project's own, or a ready one to learn from or change (glass_language lists them).",
        annotations(read_only_hint = true)
    )]
    async fn glass_get(&self, ct: CancellationToken, Parameters(a): Parameters<GlassGetArgs>) -> Result<Json<GlassText>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let (text, look, own) = find(s, &a.name)?;
            Ok(GlassText {
                kind: if look { "look" } else { "screen" }.into(),
                name: a.name,
                own,
                text,
            })
        })
        .await
    }

    #[tool(
        description = "Save a game screen written in Glass (assets/ui/NAME.glass), or a look of the game's own (text starting with `look`, saved as NAME.look). Mistakes come back with the line and how to put them right. `from` copies a ready screen instead, in another `look` if you like: {\"name\":\"hud\",\"from\":\"adventure_hud\",\"look\":\"parchment\"}. The answer has notes on what would keep players from reading or using it: put the `bad` ones right, then see it with glass_preview. Scripts use it like any screen: game.ui(player, \"hud\") shows it, game.ui_set(player, \"health\", 50) sets a value, \"ui_click\" (player, id, screen, button, shift) tells clicks and \"ui_input\" (player, id, text, screen) what was typed or set with sliders, toggles and choices.",
        annotations(idempotent_hint = true)
    )]
    async fn glass_save(&self, ct: CancellationToken, Parameters(a): Parameters<GlassSaveArgs>) -> Result<Json<GlassSaved>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let text = match (&a.from, a.text.is_empty()) {
                (Some(f), true) => {
                    let (t, look, _) = find(s, f)?;
                    if look { t } else { dressed(&t, a.look.as_deref()) }
                }
                (None, false) if a.look.is_none() => a.text.clone(),
                (None, false) => return Err(ApiError::invalid("look", "goes with `from`; write `look NAME` in the text")),
                _ => return Err(ApiError::invalid("text", "give text, or `from` with a ready screen, not both")),
            };
            let info = s.glass_save(&a.name, &text)?;
            let notes = match &info {
                Some(_) => {
                    let l = s.ui_get(&a.name)?;
                    notes(&l, &l.preview)
                }
                None => vec![],
            };
            Ok(GlassSaved {
                kind: if info.is_some() { "screen" } else { "look" }.into(),
                name: a.name,
                screen: info,
                notes,
            })
        })
        .await
    }

    #[tool(
        description = "A Glass screen as players see it, over a render of the open world: the real letters, looks and item pictures. Give a saved or ready screen's name, or text to try. `pages` shows several pages side by side ([\"*\"]: all), `look` tries another look, `values` other values, `focus` puts the focus on an id. Also lists everything on it with its place, and notes from a check of every page on four window shapes: small or faint letters, things off the window or over each other, small buttons, buttons the arrow keys cannot reach, no clear first choice.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<GlassPreview>()
    )]
    async fn glass_preview(&self, ct: CancellationToken, Parameters(a): Parameters<GlassPreviewArgs>) -> Result<CallToolResult, ToolError> {
        let go = async {
            let (w, h) = (size("width", a.width)?, size("height", a.height)?);
            let (name, text, look) = (a.name.clone(), a.text.clone(), a.look.clone());
            let layout = self
                .session_call(move |s| {
                    let text = match (name, text) {
                        (Some(n), None) => match find(s, &n)? {
                            (t, false, _) => t,
                            _ => {
                                return Err(ApiError::invalid(
                                    "name",
                                    format!("'{n}' is a look; give a screen, and look: \"{n}\""),
                                ));
                            }
                        },
                        (None, Some(t)) => t,
                        _ => return Err(ApiError::invalid("name", "give name or text, not both")),
                    };
                    s.glass_read(&dressed(&text, look.as_deref())).map_err(wrong)
                })
                .await?;
            let Some(g) = layout.glass.clone() else {
                return Err(ApiError::internal("not a Glass screen"));
            };
            let mut values = layout.preview.clone();
            values.extend(a.values.clone().unwrap_or_default());
            let all: Vec<String> = g.glass.pages.iter().map(|p| p.name.clone()).collect();
            let pages: Vec<Option<String>> = if a.pages.iter().any(|p| p == "*") {
                all.iter().take(PAGES).cloned().map(Some).collect()
            } else {
                if let Some(p) = a.pages.iter().find(|p| !all.contains(p)) {
                    return Err(ApiError::invalid("pages", format!("no page '{p}'")).with_hint(format!("pages: {}", all.join(", "))));
                }
                a.pages.iter().take(PAGES).cloned().map(Some).collect()
            };
            let pages = if pages.is_empty() { vec![None] } else { pages };
            let camera = self.eyes(a.camera.as_ref()).await?;
            let view = ViewRequest {
                camera,
                width: w,
                height: h,
                view: Default::default(),
                frames: None,
            };
            let (world, root, dir, renderer) = self.backdrop(ct.clone(), view, a.plain.then_some([38, 44, 52])).await?;
            let (mut pictures, mut out) = (Vec::new(), Vec::new());
            for p in pages {
                let mut v = values.clone();
                if let Some(p) = &p {
                    v.insert("page".into(), p.as_str().into());
                }
                let icons = self.glass_icons(&layout, &v, &BTreeMap::new()).await?;
                let mut icon = |n: &str| icons.get(n).map(|i| (i.width, i.height, i.rgba.clone()));
                let mut img = world.clone();
                let (hits, focus) = g.show(&mut img.rgba, (w, h), &v, a.focus.as_deref(), &mut icon);
                if let Some(f) = &a.focus
                    && focus.as_ref() != Some(f)
                    && a.pages.len() < 2
                {
                    return Err(ApiError::invalid("focus", format!("nothing to click here has the id '{f}'")));
                }
                pictures.push(img);
                out.push(GlassPage {
                    page: p.or_else(|| all.first().cloned()).unwrap_or_default(),
                    things: hits
                        .into_iter()
                        .map(|t| GlassThing {
                            focus: focus.as_ref() == Some(&t.id),
                            kind: t.kind.into(),
                            rect: t.rect.map(|v| v.round() as i32),
                            click: t.click,
                            off: t.off,
                            text: t.text,
                            id: t.id,
                        })
                        .collect(),
                });
            }
            let sheet = if pictures.len() == 1 {
                pictures.remove(0)
            } else {
                crate::screen_tools::side_by_side(&pictures)
            };
            let path = save(&dir, "glass", &sheet)?;
            let mut say = Vec::new();
            if all.len() > 1 {
                say.push(format!("pages: {}", all.join(", ")));
            }
            Ok::<_, ApiError>((
                GlassPreview {
                    rendered: Rendered {
                        path: rel(&root, &path),
                        width: sheet.width,
                        height: sheet.height,
                        cameras: vec![camera],
                        renderer,
                        notes: say,
                    },
                    pages: out,
                    notes: notes(&layout, &values),
                },
                sheet,
            ))
        };
        let (data, img) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }
}
