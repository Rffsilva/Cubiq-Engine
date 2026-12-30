//! Game screens over MCP: HUDs and menus (crate voxel-ui). Save, read,
//! list, delete, and a preview that draws a screen over a render of the
//! open world, with warnings about layout problems.

use std::collections::BTreeMap;

use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::ApiError;
use voxel_api::render::{CameraPose, CameraSpec, Image, ViewRequest};
use voxel_api::session::screens::ScreenInfo;
use voxel_ui::letters::Letters;
use voxel_ui::{Kind, Layout, Placed};

use crate::image as im;
use crate::render_tools::{Rendered, image_result, rel, save, size};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScreenList {
    pub screens: Vec<ScreenInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ScreenName {
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScreenFile {
    pub name: String,
    pub screen: Layout,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ScreenSave {
    /// a-z, 0-9, '-', '_'.
    pub name: String,
    pub screen: Layout,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScreenDeleted {
    pub deleted: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ScreenPreviewArgs {
    /// A saved screen's name...
    #[serde(default)]
    pub name: Option<String>,
    /// ...or a screen to try without saving.
    #[serde(default)]
    pub screen: Option<Layout>,
    /// Values to fill in ({"health": 40, "score": 900}). Default: the
    /// screen's own `preview` values.
    #[serde(default)]
    pub values: Option<BTreeMap<String, serde_json::Value>>,
    /// Where the world is seen from. Default: a player's eyes at the first
    /// spawn point (or the ground at 0, 0), looking along +x.
    #[serde(default)]
    pub camera: Option<CameraSpec>,
    /// Leave the world out: a plain background, which takes no time and
    /// needs no graphics card.
    #[serde(default)]
    pub plain: bool,
    /// Pixels (default 1280 x 720).
    #[serde(default = "w1280")]
    pub width: u32,
    #[serde(default = "h720")]
    pub height: u32,
    /// Other screen sizes to check too, as [width, height] (at most 3), for
    /// example [[1080, 1080], [2560, 1080]]: square and very wide screens
    /// show elements that crowd or leave the screen. Drawn over a plain
    /// background, side by side with the main picture.
    #[serde(default)]
    pub aspects: Vec<[u32; 2]>,
}

fn w1280() -> u32 {
    1280
}
fn h720() -> u32 {
    720
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlacedInfo {
    pub id: String,
    pub kind: Kind,
    /// Left, top, width, height, pixels of the main picture.
    pub rect: [i32; 4],
    /// Text with values filled in.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
}

#[derive(Serialize, JsonSchema)]
pub struct ScreenPreview {
    #[serde(flatten)]
    pub rendered: Rendered,
    /// Elements drawn on the main picture, in drawing order (hidden ones,
    /// whose show_if value is not set, are left out).
    pub elements: Vec<PlacedInfo>,
    /// Layout problems found, at every size checked.
    pub warnings: Vec<String>,
}

/// Layout problems of a screen placed on a `w` x `h` screen.
pub fn warnings(
    layout: &Layout,
    placed: &[Placed],
    w: f64,
    h: f64,
    values: &BTreeMap<String, serde_json::Value>,
    letters: &mut Letters,
) -> Vec<String> {
    let mut out = Vec::new();
    let at = format!("at {w:.0}x{h:.0}");
    for p in placed {
        let [x, y, pw, ph] = p.rect;
        if x + pw <= 0.0 || y + ph <= 0.0 || x >= w || y >= h {
            out.push(format!("'{}' is off the screen {at}", p.id));
        } else if x < -0.5 || y < -0.5 || x + pw > w + 0.5 || y + ph > h + 0.5 {
            out.push(format!("'{}' is partly off the screen {at}", p.id));
        }
        if p.kind == Kind::Input {
            let tw = letters.line(&p.text, p.font as f32).size().x as f64;
            if tw > pw - 12.0 + 1.0 {
                out.push(format!(
                    "'{}': text \"{}\" is {tw:.0} px wide but its field is {pw:.0} px {at}, so only a part of it shows",
                    p.id, p.text
                ));
            }
        } else if voxel_ui::letters::written(p) {
            // The window wraps text to its box, so only a word can be too
            // wide, and what is too long gets too tall.
            let word = letters.widest_word(&p.text, p.font as f32) as f64;
            let g = letters.element(p);
            let (lines, tall) = (g.rows.len(), g.size().y as f64);
            if word > pw - 4.0 + 1.0 {
                out.push(format!(
                    "'{}': text \"{}\" has a word {word:.0} px wide but its box is {pw:.0} px {at}, so the word is cut in two; make the box wider or the font smaller",
                    p.id, p.text
                ));
            }
            // One line may stand out by the air above and below its letters.
            let need = if lines > 1 { tall } else { p.font };
            if need > ph + 1.0 {
                out.push(format!(
                    "'{}': text \"{}\" takes {lines} line{} {tall:.0} px high but its box is {ph:.0} px high {at}; make the box wider or higher, or the font smaller",
                    p.id,
                    p.text,
                    if lines > 1 { "s," } else { "," }
                ));
            }
        }
    }
    let buttons: Vec<&Placed> = placed.iter().filter(|p| p.click && !p.follow).collect();
    for (i, a) in buttons.iter().enumerate() {
        for b in &buttons[i + 1..] {
            let (ra, rb) = (a.rect, b.rect);
            if ra[0] < rb[0] + rb[2] && rb[0] < ra[0] + ra[2] && ra[1] < rb[1] + rb[3] && rb[1] < ra[1] + ra[3] {
                out.push(format!(
                    "buttons '{}' and '{}' overlap {at}: a click hits only the later one",
                    a.id, b.id
                ));
            }
        }
    }
    let missing: Vec<String> = layout.value_names().into_iter().filter(|n| !values.contains_key(n)).collect();
    if !missing.is_empty() {
        out.push(format!(
            "values used but not given: {} (their text shows empty, bars empty, show_if elements hidden; add them to `preview` or `values`)",
            missing.join(", ")
        ));
    }
    out
}

/// How round the window draws an element's corners, pixels.
fn round_of(p: &Placed) -> f64 {
    let share = match p.kind {
        Kind::Panel => 0.04,
        Kind::Bar | Kind::Button => 0.2,
        Kind::Input => 0.15,
        Kind::Text | Kind::Icon => 0.1,
        Kind::Slot => 0.0,
    };
    (p.rect[3] * share).min(10.0)
}

/// A box with round corners and smooth edges, filled or (`line`) only its
/// edge, one pixel wide.
fn rounded(img: &mut Image, [x, y, w, h]: [f64; 4], round: f64, color: [u8; 4], line: bool) {
    let round = round.min(w / 2.0).min(h / 2.0).max(0.0);
    let (x1, y1) = ((x + w).ceil().min(img.width as f64), (y + h).ceil().min(img.height as f64));
    for py in y.floor().max(0.0) as u32..y1.max(0.0) as u32 {
        for px in x.floor().max(0.0) as u32..x1.max(0.0) as u32 {
            // How far outside the box the pixel's middle is.
            let dx = (px as f64 + 0.5 - x - w / 2.0).abs() - (w / 2.0 - round);
            let dy = (py as f64 + 0.5 - y - h / 2.0).abs() - (h / 2.0 - round);
            let far = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - round;
            let mut a = (0.5 - far).clamp(0.0, 1.0);
            if line {
                a -= (-0.5 - far).clamp(0.0, 1.0);
            }
            a *= color[3] as f64 / 255.0;
            let d = ((py * img.width + px) * 4) as usize;
            voxel_ui::letters::blend(&mut img.rgba[d..d + 3], color, a as f32);
        }
    }
}

/// One line of text at a corner of its box: `at` is the point and `side`
/// says which part of the line stands there (0 left or top, 0.5 middle, 1
/// right or bottom).
#[allow(clippy::too_many_arguments)]
fn write(
    img: &mut Image,
    letters: &mut Letters,
    text: &str,
    size: f32,
    at: [f32; 2],
    side: [f32; 2],
    color: [u8; 4],
    shadow: Option<(f32, u8)>,
) {
    let g = letters.line(text, size);
    let at = [at[0] - g.size().x * side[0], at[1] - g.size().y * side[1]];
    let mut copies = Vec::new();
    if let Some((d, a)) = shadow {
        copies.push(([at[0] + d, at[1] + d], [0, 0, 0, a]));
    }
    copies.push((at, color));
    letters.paint(&mut img.rgba, img.width as usize, &g, &copies);
}

/// Draw placed elements onto a picture of the same size.
///
/// `icon` draws a prefab as an item, some pixels square. `letters` are the
/// window's own: text breaks and wraps as players see it.
pub fn draw(img: &mut Image, placed: &[Placed], icon: &mut dyn FnMut(&str, u32) -> Option<Image>, letters: &mut Letters) {
    for p in placed {
        if p.kind == Kind::Icon {
            let [x, y, w, h] = p.rect.map(|v| v.round() as i32);
            if let Some(bg) = p.background {
                rounded(img, p.rect, round_of(p), bg, false);
            }
            let px = (w.min(h) as f64 * 0.8).round().clamp(16.0, 512.0) as u32;
            if let Some(pic) = (!p.text.is_empty()).then(|| icon(&p.text, px)).flatten() {
                paste(img, &pic, x + (w - px as i32) / 2, y + (h - px as i32) / 2, 1.0);
            }
            continue;
        }
        let [x, y, w, h] = p.rect.map(|v| v.round() as i32);
        if let Some(i) = &p.item {
            if let Some(bg) = p.background.filter(|_| !p.follow) {
                rounded(img, p.rect, 0.0, bg, false);
                if p.frame {
                    // Sunk into the panel: dark top left, light bottom right.
                    let [rx, ry, rw, rh] = p.rect;
                    let t = (rh * 0.045).max(1.0);
                    for (edge, c) in [
                        ([rx, ry, rw, t], [0, 0, 0, 130]),
                        ([rx, ry, t, rh], [0, 0, 0, 130]),
                        ([rx, ry + rh - t, rw, t], [255, 255, 255, 90]),
                        ([rx + rw - t, ry, t, rh], [255, 255, 255, 90]),
                    ] {
                        rounded(img, edge, 0.0, c, false);
                    }
                }
            }
            let px = (w.min(h) as f64 * 0.8).round().clamp(16.0, 512.0) as u32;
            if let Some(pic) = (!i.icon.is_empty()).then(|| icon(&i.icon, px)).flatten() {
                paste(
                    img,
                    &pic,
                    x + (w - px as i32) / 2,
                    y + (h - px as i32) / 2,
                    if i.dim { 0.3 } else { 1.0 },
                );
            }
            let n = i.count_text();
            if !n.is_empty() {
                let [rx, ry, rw, rh] = p.rect.map(|v| v as f32);
                let size = (p.font as f32).clamp(1.0, (rh * 0.5).max(1.0));
                let at = [rx + rw * 0.93, ry + rh * 0.99];
                let shadow = Some(((size * 0.08).max(1.0), 230));
                write(img, letters, &n, size, at, [1.0, 1.0], p.color, shadow);
            }
            if i.on {
                let t = (p.rect[3] * 0.07).max(2.0);
                let [rx, ry, rw, rh] = p.rect;
                for edge in [
                    [rx - t / 2.0, ry - t / 2.0, rw + t, t],
                    [rx - t / 2.0, ry + rh - t / 2.0, rw + t, t],
                    [rx - t / 2.0, ry - t / 2.0, t, rh + t],
                    [rx + rw - t / 2.0, ry - t / 2.0, t, rh + t],
                ] {
                    rounded(img, edge, 0.0, [255; 4], false);
                }
            }
            if !i.icon.is_empty() {
                continue;
            }
        } else {
            // What the window gives a thing without a background.
            let bg = p.background.or(match p.kind {
                Kind::Button => Some([43, 93, 140, 230]),
                Kind::Bar => Some([0, 0, 0, 150]),
                Kind::Input => Some([0, 0, 0, 170]),
                _ => None,
            });
            if let Some(bg) = bg {
                rounded(img, p.rect, round_of(p), bg, false);
            }
        }
        if p.kind == Kind::Bar {
            let full = [p.rect[0], p.rect[1], p.rect[2] * p.fill, p.rect[3]];
            if full[2] > 0.5 {
                rounded(img, full, round_of(p), p.color, false);
            }
        }
        if p.kind == Kind::Button || p.kind == Kind::Input {
            let a = if p.kind == Kind::Button { 110 } else { 120 };
            rounded(img, p.rect, round_of(p), [255, 255, 255, a], true);
        }
        let area = p.rect.map(|v| v as f32);
        if p.kind == Kind::Input {
            // One line; while empty the hint, fainter.
            let (text, color) = if p.text.is_empty() {
                (&p.hint, [255, 255, 255, 110])
            } else {
                (&p.text, p.color)
            };
            let side = match p.align {
                voxel_ui::Align::Left => 0.0,
                voxel_ui::Align::Center => 0.5,
                voxel_ui::Align::Right => 1.0,
            };
            let at = [area[0] + 6.0 + (area[2] - 12.0) * side, area[1] + area[3] * 0.5];
            write(img, letters, text, p.font as f32, at, [side, 0.5], color, None);
        }
        if voxel_ui::letters::written(p) {
            // Bar text is white over the fill; text keeps its colour.
            let c = if p.kind == Kind::Bar { [255; 4] } else { p.color };
            let g = letters.element(p);
            let at = voxel_ui::letters::place(p, area, g.size().y);
            let d = voxel_ui::letters::shadow(p.font);
            let copies = [([at[0] + d, at[1] + d], [0, 0, 0, 170]), (at, c)];
            letters.paint(&mut img.rgba, img.width as usize, &g, &copies);
        }
    }
}

/// Lay a picture with transparency over another.
fn paste(img: &mut Image, pic: &Image, x0: i32, y0: i32, opacity: f32) {
    for y in 0..pic.height as i32 {
        for x in 0..pic.width as i32 {
            let (tx, ty) = (x0 + x, y0 + y);
            if tx < 0 || ty < 0 || tx >= img.width as i32 || ty >= img.height as i32 {
                continue;
            }
            let s = ((y as u32 * pic.width + x as u32) * 4) as usize;
            let d = ((ty as u32 * img.width + tx as u32) * 4) as usize;
            let a = pic.rgba[s + 3] as f32 / 255.0 * opacity;
            let c = [pic.rgba[s], pic.rgba[s + 1], pic.rgba[s + 2], 255];
            voxel_ui::letters::blend(&mut img.rgba[d..d + 3], c, a);
        }
    }
}

fn info(placed: &[Placed]) -> Vec<PlacedInfo> {
    placed
        .iter()
        .map(|p| PlacedInfo {
            id: p.id.clone(),
            kind: p.kind,
            rect: p.rect.map(|v| v.round() as i32),
            text: p.text.clone(),
        })
        .collect()
}

/// Pictures side by side on a dark background, top aligned.
pub(crate) fn side_by_side(imgs: &[Image]) -> Image {
    let gap = 8;
    let w = imgs.iter().map(|i| i.width).sum::<u32>() + gap * (imgs.len() as u32 - 1);
    let h = imgs.iter().map(|i| i.height).max().unwrap_or(1);
    let mut out = im::blank(w, h, [24, 24, 28]);
    let mut cx = 0;
    for t in imgs {
        for y in 0..t.height {
            let src = (y * t.width * 4) as usize;
            let dst = ((y * out.width + cx) * 4) as usize;
            let n = (t.width * 4) as usize;
            out.rgba[dst..dst + n].copy_from_slice(&t.rgba[src..src + n]);
        }
        cx += t.width + gap;
    }
    out
}

impl VoxelServer {
    /// Where a preview looks from: the camera given, else a player's eyes at
    /// the first spawn point (or the ground at 0, 0).
    pub(crate) async fn eyes(&self, camera: Option<&CameraSpec>) -> Result<CameraPose, ApiError> {
        match camera {
            Some(c) => c.resolve("camera"),
            None => {
                self.session_call(|s| {
                    let spawn = s
                        .entity_list()
                        .ok()
                        .and_then(|l| l.into_iter().find(|e| e.kind == "spawn"))
                        .map(|e| e.pos);
                    let feet = match spawn {
                        Some(p) => p,
                        None => {
                            let g = s.ground_height(&[[0.0, 0.0]], &voxel_api::Cancel::new(None))?;
                            [0.0, g[0].height.unwrap_or(0.0), 0.0]
                        }
                    };
                    Ok(CameraPose {
                        position: [feet[0], feet[1] + 1.7, feet[2]],
                        yaw_deg: 0.0,
                        pitch_deg: -10.0,
                        fov_deg: 70.0,
                    })
                })
                .await
            }
        }
    }
}

#[tool_router(router = screen_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The project's game screens (HUDs and menus): name, description, element count, button ids (scripts get \"ui_click\" with these) and the value names they show.",
        annotations(read_only_hint = true)
    )]
    async fn screen_list(&self, ct: CancellationToken) -> Result<Json<ScreenList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| Ok(ScreenList { screens: s.ui_list()? }))
            .await
    }

    #[tool(description = "One saved game screen, to read or change.", annotations(read_only_hint = true))]
    async fn screen_get(&self, ct: CancellationToken, Parameters(a): Parameters<ScreenName>) -> Result<Json<ScreenFile>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let screen = s.ui_get(&a.name)?;
            if screen.glass.is_some() {
                return Err(ApiError::invalid("name", format!("'{}' is written in Glass", a.name)).with_hint("read it with glass_get"));
            }
            Ok(ScreenFile { screen, name: a.name })
        })
        .await
    }

    #[tool(
        description = "Save a game screen as a list of elements placed by hand: a HUD (health bar, score, timer, messages) or a menu (buttons). (For good looking screens that lay themselves out use Glass: glass_language, glass_save.) Sizes and offsets are in units: pixels of a 1920x1080 screen; on other screens everything scales with the height, and each element stays pinned to its anchor (top_left, top, top_right, left, center, right, bottom_left, bottom, bottom_right). offset moves it from the anchor (x right, y down; the element's own matching corner sits there). Elements: {id, kind: text|panel|bar|button|slot|icon|input, anchor, offset [x,y], size [w,h], text (\"{name}\" shows a value scripts set), font (default 32), align (of the text in its box: left, center (default) or right), color \"#RRGGBB(AA)\" (text, or a bar's fill), background (box colour), value + max (bars: value name or number, max default 100), show_if (shown only while that value is set and not 0/\"\"/false)}. A slot shows an item: value names a value that is a prefab's name or a table {icon: prefab, count, left 0..1 (wear bar), tip, on (bright frame), dim}; click=true makes it clickable, follow=true draws it at the mouse (the carried stack), frame=false draws it flat (no light edge). An input is a field players type into: text is its starting text, hint shows while it is empty, max is how many letters it takes (default 100); scripts get \"ui_input\" (player, id, text, screen) on Enter or when the field is left, the game's keys rest while it has the focus, and bots type with play_step's type_in {\"input_id\": \"text\"}. A screen with buttons or clickable slots frees the mouse; a button with id \"close\" is also clicked by Esc. Drawn in order, later on top: list panels first. preview: example values for the editor and screen_preview. Example HUD and pause menu: {\"name\":\"hud\",\"screen\":{\"description\":\"health, coins, pause menu\",\"elements\":[{\"id\":\"health\",\"kind\":\"bar\",\"anchor\":\"bottom_left\",\"offset\":[40,-40],\"size\":[420,40],\"text\":\"{health} / 100\",\"font\":26,\"color\":\"#D83A3A\",\"background\":\"#000000A0\",\"value\":\"health\"},{\"id\":\"coins\",\"kind\":\"text\",\"anchor\":\"top_right\",\"offset\":[-40,30],\"size\":[400,60],\"text\":\"Coins: {coins}\",\"font\":40},{\"id\":\"menu_bg\",\"kind\":\"panel\",\"anchor\":\"center\",\"size\":[520,360],\"background\":\"#000000B0\",\"show_if\":\"paused\"},{\"id\":\"resume\",\"kind\":\"button\",\"anchor\":\"center\",\"offset\":[0,-60],\"size\":[360,90],\"text\":\"Resume\",\"background\":\"#2B5D8CE6\",\"show_if\":\"paused\"},{\"id\":\"quit\",\"kind\":\"button\",\"anchor\":\"center\",\"offset\":[0,60],\"size\":[360,90],\"text\":\"Quit\",\"background\":\"#8C2B2BE6\",\"show_if\":\"paused\"}],\"preview\":{\"health\":72,\"coins\":15,\"paused\":true}}}. Check it with screen_preview. Scripts: game.ui(player, \"hud\") shows it, game.ui_set(player, \"health\", 50) sets a value, and the \"ui_click\" event (player, button_id, screen, \"left\"|\"right\", shift) fires on button clicks.",
        annotations(idempotent_hint = true)
    )]
    async fn screen_save(&self, ct: CancellationToken, Parameters(a): Parameters<ScreenSave>) -> Result<Json<ScreenInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.ui_save(&a.name, &a.screen)).await
    }

    #[tool(
        description = "Delete a saved game screen (HUD, menu or panel layout).",
        annotations(destructive_hint = true)
    )]
    async fn screen_delete(&self, ct: CancellationToken, Parameters(a): Parameters<ScreenName>) -> Result<Json<ScreenDeleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.ui_delete(&a.name)?;
            Ok(ScreenDeleted { deleted: a.name })
        })
        .await
    }

    #[tool(
        description = "A game screen drawn over a render of the open world, as a player would see it, plus each element's rectangle and warnings: elements off the screen, overlapping buttons, text too long for its box or with a word too wide for it, values used but not given, letters the game's fonts lack (empty boxes in the window). Give a saved name or a screen object; values default to the screen's preview values. Pass aspects (like [[1080,1080],[2560,1080]]) to check other screen shapes too, plain: true to leave the world out (much faster without a graphics card). Text has the window's own letters (the game's fonts first) and breaks and wraps to its box as players see it.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<ScreenPreview>()
    )]
    async fn screen_preview(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<ScreenPreviewArgs>,
    ) -> Result<CallToolResult, ToolError> {
        let go = async {
            let (w, h) = (size("width", a.width)?, size("height", a.height)?);
            if a.aspects.len() > 3 {
                return Err(ApiError::invalid("aspects", "at most 3 sizes"));
            }
            for (i, [aw, ah]) in a.aspects.iter().enumerate() {
                // Only placed, not rendered: any real screen size.
                if !(64..=8192).contains(aw) || !(64..=8192).contains(ah) {
                    return Err(ApiError::invalid(format!("aspects[{i}]"), "width and height from 64 to 8192"));
                }
            }
            let layout = match (a.name.clone(), a.screen.clone()) {
                (Some(n), None) => self.session_call(move |s| s.ui_get(&n)).await?,
                (None, Some(l)) => l,
                _ => return Err(ApiError::invalid("name", "give name or screen, not both")),
            };
            if layout.glass.is_some() {
                return Err(ApiError::invalid("name", "it is written in Glass").with_hint("see it with glass_preview"));
            }
            if let Some((f, m)) = layout.problems().into_iter().next() {
                return Err(ApiError::invalid(format!("screen.{f}"), m));
            }
            let values = a.values.clone().unwrap_or_else(|| layout.preview.clone());
            let camera = self.eyes(a.camera.as_ref()).await?;
            let view = ViewRequest {
                camera,
                width: w,
                height: h,
                view: Default::default(),
                frames: None,
            };
            let (mut img, root, dir, rinfo) = self.backdrop(ct.clone(), view, a.plain.then_some([70, 90, 110])).await?;
            let placed = layout.place(w as f64, h as f64, &values);
            let fonts = self.session_call(|s| Ok(s.project_fonts())).await?;
            let missing = layout.missing_letters(&values, &fonts);
            let mut letters = Letters::new(fonts);
            let mut warns = warnings(&layout, &placed, w as f64, h as f64, &values, &mut letters);
            warns.extend(voxel_api::session::screens::letters_warning(&missing));
            // The items' pictures, drawn where the project is.
            let want: std::collections::BTreeSet<(String, u32)> = placed
                .iter()
                .chain(
                    &a.aspects
                        .iter()
                        .flat_map(|[aw, ah]| layout.place(h as f64 * *aw as f64 / *ah as f64, h as f64, &values))
                        .collect::<Vec<_>>(),
                )
                .filter_map(|p| {
                    let px = (p.rect[2].round().min(p.rect[3].round()) * 0.8).round().clamp(16.0, 512.0) as u32;
                    if p.kind == Kind::Icon {
                        return (!p.text.is_empty()).then(|| (p.text.clone(), px));
                    }
                    p.item.as_ref().filter(|i| !i.icon.is_empty()).map(|i| (i.icon.clone(), px))
                })
                .collect();
            let icons: BTreeMap<(String, u32), Image> = self
                .session_call(move |s| {
                    Ok(want
                        .into_iter()
                        .filter_map(|k| Some((k.clone(), s.item_icon(&k.0, k.1).ok()?)))
                        .collect())
                })
                .await?;
            for p in placed.iter().filter(|p| p.kind == Kind::Icon && !p.text.is_empty()) {
                if !icons.keys().any(|(n, _)| *n == p.text) {
                    warns.push(format!(
                        "an icon shows '{}', but there is no prefab or library prop or character of that name",
                        p.text
                    ));
                }
            }
            let mut icon = |n: &str, px: u32| icons.get(&(n.to_string(), px)).cloned();
            draw(&mut img, &placed, &mut icon, &mut letters);
            let mut pictures = vec![img];
            for [aw, ah] in &a.aspects {
                let p = layout.place(*aw as f64, *ah as f64, &values);
                for wn in warnings(&layout, &p, *aw as f64, *ah as f64, &values, &mut letters) {
                    if !warns.contains(&wn) {
                        warns.push(wn);
                    }
                }
                // Same height as the main picture, so they read side by side.
                let sh = h;
                let sw = ((*aw as f64 / *ah as f64) * sh as f64).round().max(16.0) as u32;
                let mut other = im::blank(sw, sh, [70, 90, 110]);
                draw(&mut other, &layout.place(sw as f64, sh as f64, &values), &mut icon, &mut letters);
                im::label(&mut other, 8, 8, &format!("{aw}x{ah}"), 2, [255, 255, 255]);
                pictures.push(other);
            }
            let sheet = if pictures.len() == 1 {
                pictures.remove(0)
            } else {
                side_by_side(&pictures)
            };
            let path = save(&dir, "screen", &sheet)?;
            let over = if a.plain { "a plain background" } else { "the world" };
            let mut notes = vec![format!("{w}x{h} over {over}; {} elements shown", placed.len())];
            if !a.aspects.is_empty() {
                notes.push("then the other sizes over a plain background, scaled to the same height".into());
            }
            if rinfo.software {
                notes.push("rendered on a software GPU: correct but slow; plain: true leaves the world out and is done at once".into());
            }
            Ok::<_, ApiError>((
                sheet.clone(),
                ScreenPreview {
                    rendered: Rendered {
                        path: rel(&root, &path),
                        width: sheet.width,
                        height: sheet.height,
                        cameras: vec![camera],
                        renderer: rinfo,
                        notes,
                    },
                    elements: info(&placed),
                    warnings: warns,
                },
            ))
        };
        let (img, data) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_has_no_warnings_and_problems_are_found() {
        let mut own = Letters::new(Vec::new());
        let l = voxel_ui::example();
        let v = l.preview.clone();
        let p = l.place(1280.0, 720.0, &v);
        assert_eq!(warnings(&l, &p, 1280.0, 720.0, &v, &mut own), Vec::<String>::new());

        let mut l = Layout::default();
        let a = l.add(Kind::Button);
        let b = l.add(Kind::Button);
        l.elements[b].offset = [100.0, 10.0];
        let t = l.add(Kind::Text);
        l.elements[t].text = "A very long line of text that cannot fit {name}".into();
        l.elements[t].anchor = voxel_ui::Anchor::TopLeft;
        l.elements[t].offset = [-100.0, 0.0];
        l.elements[a].show_if = "menu".into();
        let v = BTreeMap::from([("menu".into(), serde_json::json!(true))]);
        let p = l.place(1920.0, 1080.0, &v);
        let w = warnings(&l, &p, 1920.0, 1080.0, &v, &mut own);
        assert!(w.iter().any(|s| s.contains("'button1' and 'button2' overlap")), "{w:?}");
        assert!(w.iter().any(|s| s.contains("'text1' is partly off")), "{w:?}");
        assert!(w.iter().any(|s| s.contains("'text1': text")), "{w:?}");
        assert!(w.iter().any(|s| s.contains("not given: name")), "{w:?}");

        let mut img = im::blank(320, 180, [0, 0, 0]);
        draw(
            &mut img,
            &voxel_ui::example().place(320.0, 180.0, &voxel_ui::example().preview),
            &mut |_, _| None,
            &mut own,
        );
        assert!(img.rgba.chunks(4).any(|px| px[0] > 150 && px[1] < 100));
    }

    /// Dev team issue #284: pictures broke text differently from the window.
    #[test]
    fn text_breaks_as_in_the_window() {
        let mut own = Letters::new(Vec::new());
        let mut l = Layout::default();
        let i = l.add(Kind::Text);
        l.elements[i].size = [300.0, 400.0];
        l.elements[i].text = "{line}".into();
        let none = [0u8, 0, 0];
        // The lines of writing in the picture, and its warnings.
        let mut look = |line: &str, tall: f64| {
            l.elements[i].size[1] = tall;
            let v = BTreeMap::from([("line".to_string(), serde_json::json!(line))]);
            let p = l.place(1920.0, 1080.0, &v);
            let mut img = im::blank(1920, 1080, none);
            draw(&mut img, &p, &mut |_, _| None, &mut own);
            let lit = |x: u32, y: u32| img.rgba[((y * 1920 + x) * 4) as usize] > 120;
            let rows: Vec<bool> = (0..1080).map(|y| (0..1920).any(|x| lit(x, y))).collect();
            let [x, _, w, _] = p[0].rect.map(|v| v as u32);
            assert!(
                (0..1080).all(|y| (0..1920).all(|c| (c >= x && c < x + w) || !lit(c, y))),
                "outside the box"
            );
            let lines = rows.windows(2).filter(|r| !r[0] && r[1]).count();
            (lines, warnings(&l, &p, 1920.0, 1080.0, &v, &mut own))
        };
        let nothing = Vec::<String>::new();
        assert_eq!(look("AAA\nBBB", 400.0), (2, nothing.clone()));
        assert_eq!(look("AAA\\nBBB", 400.0), (2, nothing.clone()));
        let long = "THIS LONG LINE OF WORDS DOES NOT FIT INTO ONE LINE";
        let (lines, w) = look(long, 400.0);
        assert!(lines > 2 && w.is_empty(), "{lines} {w:?}");
        let (_, w) = look(long, 50.0);
        assert!(w.len() == 1 && w[0].contains("lines, "), "{w:?}");
        let (_, w) = look("INCOMPREHENSIBILITIESANDMORE", 400.0);
        assert!(w.len() == 1 && w[0].contains("cut in two"), "{w:?}");
    }
}
