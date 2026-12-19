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

/// Bitmap font scale for a text size in pixels.
fn scale_for(font: f64) -> i32 {
    (font / 12.0).round().clamp(1.0, 4.0) as i32
}

/// Rough width of text in a font of `font` pixels: the bitmap font's
/// width scaled to that size (about half the size per letter, like most
/// game fonts).
fn text_px(text: &str, font: f64) -> f64 {
    im::text_width(text, 1) as f64 * font / 12.0
}

/// Layout problems of a screen placed on a `w` x `h` screen.
pub fn warnings(layout: &Layout, placed: &[Placed], w: f64, h: f64, values: &BTreeMap<String, serde_json::Value>) -> Vec<String> {
    let mut out = Vec::new();
    let at = format!("at {w:.0}x{h:.0}");
    for p in placed {
        let [x, y, pw, ph] = p.rect;
        if x + pw <= 0.0 || y + ph <= 0.0 || x >= w || y >= h {
            out.push(format!("'{}' is off the screen {at}", p.id));
        } else if x < -0.5 || y < -0.5 || x + pw > w + 0.5 || y + ph > h + 0.5 {
            out.push(format!("'{}' is partly off the screen {at}", p.id));
        }
        if !p.text.is_empty() && p.kind != Kind::Panel {
            let tw = text_px(&p.text, p.font);
            if tw > pw + 1.0 {
                out.push(format!(
                    "'{}': text \"{}\" is about {:.0} px wide but its box is {:.0} px {at}; make the box wider or the font smaller",
                    p.id, p.text, tw, pw
                ));
            }
            if p.font > ph + 1.0 {
                out.push(format!("'{}': text is taller than its box {at}", p.id));
            }
        }
    }
    let buttons: Vec<&Placed> = placed.iter().filter(|p| p.kind == Kind::Button).collect();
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

fn rgb(c: [u8; 4]) -> ([u8; 3], f32) {
    ([c[0], c[1], c[2]], c[3] as f32 / 255.0)
}

/// Edge of the pictures icons are drawn from, pixels.
pub const ICON_PX: u32 = 128;

/// The pictures the icons of `placed` show (missing names are left out;
/// [`warnings`]-style problems are the caller's).
pub fn icon_names(placed: &[Placed]) -> Vec<String> {
    let mut v: Vec<String> = placed
        .iter()
        .filter(|p| p.kind == Kind::Icon && !p.text.is_empty())
        .map(|p| p.text.clone())
        .collect();
    v.sort();
    v.dedup();
    v
}

/// [`draw`], with the pictures of icons (`ICON_PX` square RGBA by name).
pub fn draw_with(img: &mut Image, placed: &[Placed], icons: &BTreeMap<String, Vec<u8>>) {
    for p in placed {
        if p.kind == Kind::Icon {
            let [x, y, w, h] = p.rect.map(|v| v.round() as i32);
            if let Some(bg) = p.background {
                let (c, a) = rgb(bg);
                im::fill_rect(img, x, y, w, h, c, a);
            }
            if let Some(pic) = icons.get(&p.text) {
                // The picture fills the element's square, centred.
                let side = w.min(h).max(1);
                let (ox, oy) = (x + (w - side) / 2, y + (h - side) / 2);
                for j in 0..side {
                    for i in 0..side {
                        let sx = (i as u32 * ICON_PX / side as u32).min(ICON_PX - 1);
                        let sy = (j as u32 * ICON_PX / side as u32).min(ICON_PX - 1);
                        let k = ((sy * ICON_PX + sx) * 4) as usize;
                        let a = pic[k + 3] as f32 / 255.0;
                        if a > 0.0 {
                            im::fill_rect(img, ox + i, oy + j, 1, 1, [pic[k], pic[k + 1], pic[k + 2]], a);
                        }
                    }
                }
            }
            continue;
        }
        let [x, y, w, h] = p.rect.map(|v| v.round() as i32);
        if let Some(bg) = p.background {
            let (c, a) = rgb(bg);
            im::fill_rect(img, x, y, w, h, c, a);
        } else if p.kind == Kind::Button {
            im::fill_rect(img, x, y, w, h, [43, 93, 140], 0.9);
        }
        if p.kind == Kind::Bar {
            let (c, a) = rgb(p.color);
            im::fill_rect(img, x, y, (w as f64 * p.fill).round() as i32, h, c, a);
        }
        if p.kind == Kind::Button {
            let edge = [220, 230, 240];
            im::line(img, (x, y), (x + w - 1, y), edge, 0.6);
            im::line(img, (x, y + h - 1), (x + w - 1, y + h - 1), edge, 0.6);
            im::line(img, (x, y), (x, y + h - 1), edge, 0.6);
            im::line(img, (x + w - 1, y), (x + w - 1, y + h - 1), edge, 0.6);
        }
        if !p.text.is_empty() && p.kind != Kind::Panel {
            let s = scale_for(p.font);
            let (tw, th) = (im::text_width(&p.text, s) - s, 7 * s);
            let (tx, ty) = (x + (w - tw) / 2, y + (h - th) / 2);
            // Bar text is white over the fill; text keeps its colour.
            let c = if p.kind == Kind::Bar { [255, 255, 255] } else { rgb(p.color).0 };
            im::text(img, tx + s.max(1) / 2 + 1, ty + 1, &p.text, s, [0, 0, 0]);
            im::text(img, tx, ty, &p.text, s, c);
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
fn side_by_side(imgs: &[Image]) -> Image {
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
            Ok(ScreenFile {
                screen: s.ui_get(&a.name)?,
                name: a.name,
            })
        })
        .await
    }

    #[tool(
        description = "Save a game screen: a HUD (health bar, score, timer, messages) or a menu (buttons). Sizes and offsets are in units: pixels of a 1920x1080 screen; on other screens everything scales with the height, and each element stays pinned to its anchor (top_left, top, top_right, left, center, right, bottom_left, bottom, bottom_right). offset moves it from the anchor (x right, y down; the element's own matching corner sits there). Elements: {id, kind: text|panel|bar|button, anchor, offset [x,y], size [w,h], text (\"{name}\" shows a value scripts set), font (default 32), color \"#RRGGBB(AA)\" (text, or a bar's fill), background (box colour), value + max (bars: value name or number, max default 100), show_if (shown only while that value is set and not 0/\"\"/false)}. Drawn in order, later on top: list panels first. preview: example values for the editor and screen_preview. Example HUD and pause menu: {\"name\":\"hud\",\"screen\":{\"description\":\"health, coins, pause menu\",\"elements\":[{\"id\":\"health\",\"kind\":\"bar\",\"anchor\":\"bottom_left\",\"offset\":[40,-40],\"size\":[420,40],\"text\":\"{health} / 100\",\"font\":26,\"color\":\"#D83A3A\",\"background\":\"#000000A0\",\"value\":\"health\"},{\"id\":\"coins\",\"kind\":\"text\",\"anchor\":\"top_right\",\"offset\":[-40,30],\"size\":[400,60],\"text\":\"Coins: {coins}\",\"font\":40},{\"id\":\"menu_bg\",\"kind\":\"panel\",\"anchor\":\"center\",\"size\":[520,360],\"background\":\"#000000B0\",\"show_if\":\"paused\"},{\"id\":\"resume\",\"kind\":\"button\",\"anchor\":\"center\",\"offset\":[0,-60],\"size\":[360,90],\"text\":\"Resume\",\"background\":\"#2B5D8CE6\",\"show_if\":\"paused\"},{\"id\":\"quit\",\"kind\":\"button\",\"anchor\":\"center\",\"offset\":[0,60],\"size\":[360,90],\"text\":\"Quit\",\"background\":\"#8C2B2BE6\",\"show_if\":\"paused\"}],\"preview\":{\"health\":72,\"coins\":15,\"paused\":true}}}. Check it with screen_preview. Scripts: game.ui(player, \"hud\") shows it, game.ui_set(player, \"health\", 50) sets a value, and the \"ui_click\" event (player, button_id, screen) fires on button clicks.",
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
        description = "A game screen drawn over a render of the open world, as a player would see it, plus each element's rectangle and warnings: elements off the screen, overlapping buttons, text too wide for its box, values used but not given. Give a saved name or a screen object; values default to the screen's preview values. Pass aspects (like [[1080,1080],[2560,1080]]) to check other screen shapes too. Text is drawn in a simple block font, so judge placement and size, not the font's look.",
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
            if let Some((f, m)) = layout.problems().into_iter().next() {
                return Err(ApiError::invalid(format!("screen.{f}"), m));
            }
            let values = a.values.clone().unwrap_or_else(|| layout.preview.clone());
            let camera: CameraPose = match &a.camera {
                Some(c) => c.resolve("camera")?,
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
                    .await?
                }
            };
            let views = vec![ViewRequest {
                camera,
                width: w,
                height: h,
                view: Default::default(),
            }];
            let (mut imgs, root, dir, rinfo) = self.render_world_views(ct.clone(), None, views).await?;
            let mut img = imgs.remove(0);
            let placed = layout.place(w as f64, h as f64, &values);
            let mut warns = warnings(&layout, &placed, w as f64, h as f64, &values);
            let names = icon_names(&placed);
            let icons: BTreeMap<String, Vec<u8>> = self
                .session_call(move |s| {
                    Ok(names
                        .into_iter()
                        .filter_map(|n| Some((n.clone(), s.item_icon(&n, ICON_PX).ok()?)))
                        .collect())
                })
                .await?;
            for n in icon_names(&placed) {
                if !icons.contains_key(&n) {
                    warns.push(format!(
                        "an icon shows '{n}', but there is no prefab or library prop or character of that name"
                    ));
                }
            }
            draw_with(&mut img, &placed, &icons);
            let mut pictures = vec![img];
            for [aw, ah] in &a.aspects {
                let p = layout.place(*aw as f64, *ah as f64, &values);
                for wn in warnings(&layout, &p, *aw as f64, *ah as f64, &values) {
                    if !warns.contains(&wn) {
                        warns.push(wn);
                    }
                }
                // Same height as the main picture, so they read side by side.
                let sh = h;
                let sw = ((*aw as f64 / *ah as f64) * sh as f64).round().max(16.0) as u32;
                let mut other = im::blank(sw, sh, [70, 90, 110]);
                draw_with(&mut other, &layout.place(sw as f64, sh as f64, &values), &icons);
                im::label(&mut other, 8, 8, &format!("{aw}x{ah}"), 2, [255, 255, 255]);
                pictures.push(other);
            }
            let sheet = if pictures.len() == 1 {
                pictures.remove(0)
            } else {
                side_by_side(&pictures)
            };
            let path = save(&dir, "screen", &sheet)?;
            let mut notes = vec![format!("{w}x{h} over the world; {} elements shown", placed.len())];
            if !a.aspects.is_empty() {
                notes.push("then the other sizes over a plain background, scaled to the same height".into());
            }
            if rinfo.software {
                notes.push("rendered on a software GPU: correct but slow".into());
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
        let l = voxel_ui::example();
        let v = l.preview.clone();
        let p = l.place(1280.0, 720.0, &v);
        assert_eq!(warnings(&l, &p, 1280.0, 720.0, &v), Vec::<String>::new());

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
        let w = warnings(&l, &p, 1920.0, 1080.0, &v);
        assert!(w.iter().any(|s| s.contains("'button1' and 'button2' overlap")), "{w:?}");
        assert!(w.iter().any(|s| s.contains("'text1' is partly off")), "{w:?}");
        assert!(w.iter().any(|s| s.contains("'text1': text")), "{w:?}");
        assert!(w.iter().any(|s| s.contains("not given: name")), "{w:?}");

        let mut img = im::blank(320, 180, [0, 0, 0]);
        draw_with(
            &mut img,
            &voxel_ui::example().place(320.0, 180.0, &voxel_ui::example().preview),
            &BTreeMap::new(),
        );
        assert!(img.rgba.chunks(4).any(|px| px[0] > 150 && px[1] < 100));
    }
}
