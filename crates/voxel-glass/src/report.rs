//! What is wrong with a screen, in words: measured from the screen as it is
//! laid out and drawn, on several sizes of window.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use serde::Serialize;

use crate::font::Fonts;
use crate::lang::{Glass, Node, Sort, What};
use crate::paint::{GLYPH, Picture};
use crate::scene::{Hit, Stage, View, Way, next};
use crate::style::{contrast, light, over, wanted};

/// One thing to better.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct Note {
    /// `bad`: players cannot read or use it. `weak`: it works but could be better.
    pub level: String,
    /// The page it is on.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub page: String,
    /// The line of the text, 0 for the whole screen.
    pub line: usize,
    pub what: String,
}

/// The mean colour of a picture in a rectangle.
fn under(p: &Picture, r: [f32; 4]) -> [f32; 3] {
    let mut sum = [0.0f32; 3];
    let mut n = 0.0;
    for j in 0..5 {
        for i in 0..9 {
            let x = (r[0] + r[2] * (i as f32 + 0.5) / 9.0).clamp(0.0, p.width as f32 - 1.0) as usize;
            let y = (r[1] + r[3] * (j as f32 + 0.5) / 5.0).clamp(0.0, p.height as f32 - 1.0) as usize;
            let k = (y * p.width + x) * 4;
            for c in 0..3 {
                sum[c] += p.rgba[k + c] as f32 / 255.0;
            }
            n += 1.0;
        }
    }
    sum.map(|v| v / n)
}

fn plain(w: usize, h: usize, v: u8) -> Picture {
    let mut rgba = vec![v; w * h * 4];
    rgba.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
    Picture { width: w, height: h, rgba }
}

fn shared(a: [f32; 4], b: [f32; 4]) -> f32 {
    let w = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
    let h = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
    w.max(0.0) * h.max(0.0)
}

fn name(h: &Hit) -> String {
    let t: String = h.text.chars().take(28).collect();
    if t.is_empty() {
        format!("{} {}", h.kind, h.id)
    } else {
        format!("{} \"{t}\"", h.kind)
    }
}

/// Everything found, worst first. `values`: what the screen shows (its
/// preview values when none are given).
pub fn check(g: &Glass, fonts: &Arc<Fonts>, values: &crate::Values) -> Vec<Note> {
    let mut out: Vec<Note> = Vec::new();
    let mut said = HashSet::new();
    let mut say = |bad: bool, page: &str, line: usize, what: String| {
        // Copies made by `each` say the same once.
        let key: String = what.chars().take_while(|c| *c != ':').collect();
        if said.insert((page.to_string(), line, key)) {
            out.push(Note {
                level: if bad { "bad" } else { "weak" }.into(),
                page: page.into(),
                line,
                what,
            });
        }
    };
    let missing: Vec<String> = g.values().into_iter().filter(|v| !values.contains_key(v) && v != "page").collect();
    if !missing.is_empty() {
        say(
            false,
            "",
            0,
            format!("no example for the values {}: add them to a preview line", missing.join(", ")),
        );
    }
    // Long lists are cut: say so, rather than leave players without the rest.
    let mut long = Vec::new();
    g.each(&mut |n| {
        if let Some(e) = n.get("each")
            && let Some(serde_json::Value::Array(list)) = values.get(e)
            && list.len() > crate::lang::MAX_EACH
        {
            long.push((n.line, e.to_string(), list.len()));
        }
    });
    for (line, e, len) in long {
        say(
            true,
            "",
            line,
            format!(
                "each={e} has {len} entries and only the first {} are shown: page through it, or draw many at once on a canvas (game.canvas)",
                crate::lang::MAX_EACH
            ),
        );
    }
    let mut faces: Vec<(usize, String)> = g.look.rules.iter().filter_map(|r| Some((0, r.style.font.clone()?))).collect();
    g.each(&mut |n| faces.extend(n.style.font.clone().map(|f| (n.line, f))));
    for (line, f) in faces {
        if fonts.find(&f).is_none() {
            let all = crate::font::FONTS.iter().map(|f| f.0);
            say(
                true,
                "",
                line,
                format!("no font '{f}'{}: it shows in barlow", crate::lang::near(&f, all)),
            );
        }
    }
    let pages: Vec<String> = if g.pages.is_empty() {
        vec![String::new()]
    } else {
        g.pages.iter().map(|p| p.name.clone()).collect()
    };
    // Pages nothing leads to.
    if g.pages.len() > 1 {
        let mut to = BTreeSet::new();
        g.each(&mut |n: &Node| {
            to.insert(n.get("go").unwrap_or("").to_string());
        });
        for p in pages.iter().skip(1).filter(|p| !to.contains(*p)) {
            say(
                false,
                p,
                0,
                format!("no button has go={p}; only the game can open this page with the value `page`"),
            );
        }
    }
    tidy(g, &mut say);
    for page in &pages {
        one_page(g, fonts, values, page, &mut say);
    }
    out.sort_by_key(|n| (n.level != "bad", n.line));
    out
}

/// Things that stand crooked: many turns, or neighbours nudged every way.
fn tidy(g: &Glass, say: Say) {
    let telling = |n: &Node| !matches!(n.kind.what, What::Picture | What::Icon) && n.kind.name != "shape";
    let turn = |n: &Node| n.style.turn.unwrap_or(0.0).abs() as i32;
    let mut turns = BTreeSet::new();
    g.each(&mut |n| {
        if telling(n) && turn(n) != 0 {
            turns.insert(turn(n));
        }
    });
    if turns.len() > 2 {
        say(
            false,
            "",
            0,
            format!(
                "things are turned {} different ways; one or two make a style, more look like a mistake",
                turns.len()
            ),
        );
    }
    g.each(&mut |n| {
        if n.kind.name == "stack" {
            return;
        }
        let far = |c: &&Node| telling(c) && !c.has("at") && ["x", "y"].iter().any(|k| c.num(k).unwrap_or(0.0).abs() > 60.0);
        if let Some(c) = n.kids.iter().find(far) {
            say(
                false,
                "",
                c.line,
                format!(
                    "this {} is nudged far out of its {}; put it where it belongs or pin it with at=",
                    c.kind.name, n.kind.name
                ),
            );
        }
        let nudged = |k: &str| {
            n.kids
                .iter()
                .filter(|c| telling(c) && !c.has("at"))
                .filter_map(|c| c.num(k).filter(|v| *v != 0.0))
                .map(|v| v as i32)
                .collect::<BTreeSet<_>>()
                .len()
        };
        if nudged("x") > 1 || nudged("y") > 1 {
            say(
                false,
                "",
                n.line,
                format!(
                    "what stands in this {} is nudged by different x or y: it no longer lines up; use gap, pad or along",
                    n.kind.name
                ),
            );
        }
    });
}

type Say<'a> = &'a mut dyn FnMut(bool, &str, usize, String);

fn one_page(g: &Glass, fonts: &Arc<Fonts>, values: &crate::Values, page: &str, say: Say) {
    let mut stage = Stage::new(fonts.clone());
    let lay = |stage: &mut Stage, w: f32, h: f32| {
        stage.close();
        // The first picture finds the screen's name, then the page opens.
        stage.draw(g, values, &View::still(w, h));
        if !page.is_empty() {
            stage.own.insert("page".into(), page.into());
            stage.focus = None;
        }
        let prims = stage.draw(g, values, &View::still(w, h));
        // What is carried lies over other things on purpose; it comes last.
        let hits: Vec<Hit> = stage.hits.iter().filter(|h| !h.follow).cloned().collect();
        (prims, hits)
    };
    let (prims, hits) = lay(&mut stage, 1920.0, 1080.0);
    let ground: Vec<_> = prims.iter().filter(|p| p.shape() != GLYPH).copied().collect();
    let mut worlds = Vec::new();
    for v in [38u8, 200] {
        let mut p = plain(960, 540, v);
        // Half the size is enough to know what is behind the letters.
        let small: Vec<_> = ground.iter().map(|q| half(*q)).collect();
        stage.paint(&mut p, &small);
        worlds.push(p);
    }
    let texts: Vec<&Hit> = hits
        .iter()
        .filter(|h| h.what != What::Box && !h.text.trim().is_empty() && !matches!(h.what, What::Icon | What::Picture | What::Slot))
        .collect();
    let buttons_with_kids: HashSet<usize> = hits.iter().filter_map(|h| h.parent).collect();
    for h in &texts {
        let whole = hits
            .iter()
            .position(|x| std::ptr::eq(x, *h))
            .is_some_and(|i| buttons_with_kids.contains(&i));
        if h.font < 18.0 {
            say(
                true,
                page,
                h.line,
                format!("{}: letters {} high are too small to read; 20 at least", name(h), h.font as i32),
            );
        }
        if h.font > 110.0 && !matches!(h.kind, "title" | "heading" | "number") {
            say(
                false,
                page,
                h.line,
                format!(
                    "{}: letters {} high shout over everything else; a heading is 40 to 110",
                    name(h),
                    h.font as i32
                ),
            );
        }
        if h.off || whole {
            continue;
        }
        let r = h.rect.map(|v| v * 0.5);
        let mut worst = 99.0f32;
        for w in &worlds {
            let back = under(w, r);
            let ink = over(h.color, back);
            let mut c = contrast(light(ink), light(back));
            if let Some(e) = h.edge.filter(|e| e[3] > 0.3) {
                c = c.max(contrast(light(ink), light(over(e, back))));
            }
            worst = worst.min(c);
        }
        let (bad, want) = wanted(h.font);
        if worst < want {
            say(
                worst < bad,
                page,
                h.line,
                format!(
                    "{}: hard to read, contrast {worst:.1} where {want} is wanted; change its colour or put a ground or outline behind it",
                    name(h)
                ),
            );
        }
    }
    // On what players have: wide, small and tall windows.
    for (w, h) in [(1920.0, 1080.0), (1280.0, 800.0), (2560.0, 1080.0), (1024.0, 768.0)] {
        let (_, hits) = lay(&mut stage, w, h);
        let size = format!("{w}x{h}");
        for x in &hits {
            let r = x.rect;
            let telling = x.click || !x.text.is_empty() || matches!(x.what, What::Bar | What::Ring | What::Slot);
            if telling && (r[0] < -1.0 || r[1] < -1.0 || r[0] + r[2] > w + 1.0 || r[1] + r[3] > h + 1.0) {
                say(true, page, x.line, format!("{}: runs off a window of {size}", name(x)));
            }
            // Letters need air: from the edge of what holds them and from each other.
            if w == 1920.0
                && let Some(p) = x.parent.map(|p| &hits[p])
                && x.what == What::Text
                && !x.text.is_empty()
                && matches!(p.kind, "panel" | "card" | "plate")
                && (r[0] - p.rect[0] < 4.0 || p.rect[0] + p.rect[2] - r[0] - r[2] < 4.0)
            {
                say(
                    false,
                    page,
                    x.line,
                    format!("{}: touches the edge of its {}; give that pad=16 or more", name(x), p.kind),
                );
            }
            if x.squeezed < 0.9 && !x.text.trim().is_empty() {
                say(
                    x.squeezed < 0.75,
                    page,
                    x.line,
                    format!(
                        "{}: its letters are made {:.0}% smaller to fit on a window of {size}; give it more room (w, less pad, fewer things beside it) or a shorter text",
                        name(x),
                        (1.0 - x.squeezed) * 100.0
                    ),
                );
            }
            if matches!(x.kind, "button" | "tab") && x.lines > 1 + x.text.matches('\n').count() + (x.text.len() > 40) as usize {
                say(
                    x.lines > 2,
                    page,
                    x.line,
                    format!(
                        "{}: its text breaks over {} lines on a window of {size}; give it w or put fewer things beside it",
                        name(x),
                        x.lines
                    ),
                );
            }
            if w == 1920.0 && matches!(x.kind, "button" | "tab") && !x.text.is_empty() && r[3] < x.font * 1.35 {
                say(
                    false,
                    page,
                    x.line,
                    format!("{}: its letters fill it from top to bottom; give it pad or h", name(x)),
                );
            }
            if let Some(p) = x.parent.map(|p| &hits[p])
                && telling
                && matches!(p.kind, "panel" | "card" | "plate" | "button" | "tab")
                && (r[0] + r[2] > p.rect[0] + p.rect[2] + 2.0 || r[1] + r[3] > p.rect[1] + p.rect[3] + 2.0)
            {
                say(
                    true,
                    page,
                    x.line,
                    format!("{}: does not fit in its {} on a window of {size}", name(x), p.kind),
                );
            }
        }
        // Each pair once: what tells something and lies over something else that does.
        let tells: Vec<usize> = (0..hits.len())
            .filter(|&i| {
                let h = &hits[i];
                h.click || matches!(h.what, What::Text | What::Bar | What::Slot) && (h.what != What::Text || !h.text.is_empty())
            })
            .collect();
        for (k, &i) in tells.iter().enumerate() {
            for &j in &tells[k + 1..] {
                let (a, b) = (&hits[i], &hits[j]);
                let same = common(&hits, i, j).is_some_and(|c| hits[c].kind == "stack");
                if same || stands_in_of(&hits, i, j) || stands_in_of(&hits, j, i) {
                    continue;
                }
                let small = (a.rect[2] * a.rect[3]).min(b.rect[2] * b.rect[3]).max(1.0);
                if shared(a.rect, b.rect) / small > 0.12 {
                    say(
                        true,
                        page,
                        b.line,
                        format!("{} lies over {} on a window of {size}", name(b), name(a)),
                    );
                }
            }
        }
    }
    for h in hits.iter().filter(|h| h.what == What::Slot && !h.click) {
        if h.rect[3] < 34.0 || h.rect[2] < 34.0 {
            say(
                false,
                page,
                h.line,
                format!(
                    "{}: {:.0} x {:.0} is too small to know the item; 48 at least",
                    name(h),
                    h.rect[2],
                    h.rect[3]
                ),
            );
        }
    }
    for h in hits.iter().filter(|h| h.click && !h.off) {
        if h.rect[3] < 38.0 || h.rect[2] < 38.0 {
            say(
                false,
                page,
                h.line,
                format!("{}: {:.0} x {:.0} is small to hit; 44 at least", name(h), h.rect[2], h.rect[3]),
            );
        }
        // Its text is a value the preview does not give: said above.
        let mut from_value = false;
        g.each(&mut |n| from_value |= n.line == h.line && n.text.contains('{'));
        if matches!(h.what, What::Button) && h.text.is_empty() && !from_value {
            say(
                true,
                page,
                h.line,
                format!("{}: has only a picture; add say=\"what it does\"", name(h)),
            );
        }
    }
    let loud = hits.iter().filter(|h| h.classes.iter().any(|c| c == ".primary")).count();
    for (i, h) in hits.iter().enumerate().filter(|(_, h)| h.click) {
        if let Some(o) = hits[..i].iter().find(|o| o.click && o.id == h.id && o.line != h.line) {
            say(
                true,
                page,
                h.line,
                format!("{}: shows together with line {}, which has the same id '{}'", name(h), o.line, h.id),
            );
        }
    }
    if loud > 1 {
        say(
            false,
            page,
            0,
            format!("{loud} things are .primary; keep it for the one that matters most"),
        );
    }
    if g.sort == Sort::Menu {
        menu(page, &hits, say);
    } else {
        // A HUD leaves room to see the game.
        let mut mask = vec![false; 96 * 54];
        for h in &hits {
            let ground = h.catches && h.what != What::Text || matches!(h.what, What::Bar | What::Ring | What::Slot);
            if !ground {
                continue;
            }
            let c = h.rect.map(|v| v / 20.0);
            for y in c[1].max(0.0) as usize..((c[1] + c[3]).max(0.0).ceil() as usize).min(54) {
                for x in c[0].max(0.0) as usize..((c[0] + c[2]).max(0.0).ceil() as usize).min(96) {
                    mask[y * 96 + x] = true;
                }
            }
        }
        let all = mask.iter().filter(|m| **m).count() as f32 / mask.len() as f32;
        let mid = (16..38)
            .flat_map(|y| (29..67).map(move |x| y * 96 + x))
            .filter(|i| mask[*i])
            .count() as f32
            / (22.0 * 38.0);
        if all > 0.28 {
            say(
                false,
                page,
                0,
                format!("covers {:.0}% of the screen; a HUD should leave three quarters free", all * 100.0),
            );
        }
        if mid > 0.12 {
            say(
                false,
                page,
                0,
                format!("covers {:.0}% of the middle, where players look", mid * 100.0),
            );
        }
    }
}

fn stands_in_of(hits: &[Hit], mut i: usize, j: usize) -> bool {
    while let Some(p) = hits[i].parent {
        if p == j {
            return true;
        }
        i = p;
    }
    false
}

/// The nearest box two things both stand in.
fn common(hits: &[Hit], i: usize, j: usize) -> Option<usize> {
    let mut p = hits[i].parent;
    while let Some(x) = p {
        if stands_in_of(hits, j, x) {
            return Some(x);
        }
        p = hits[x].parent;
    }
    None
}

fn menu(page: &str, hits: &[Hit], say: Say) {
    let can: Vec<&Hit> = hits.iter().filter(|h| h.click && !h.off).collect();
    let Some(first) = can.iter().find(|h| h.first).or(can.first()) else {
        return;
    };
    if !can.iter().any(|h| h.first) {
        say(
            false,
            page,
            0,
            format!("nothing is marked `first`; the focus starts on {}", name(first)),
        );
    }
    // Everything the arrow keys get to.
    let mut seen: BTreeSet<&str> = BTreeSet::from([first.id.as_str()]);
    let mut open = vec![*first];
    while let Some(h) = open.pop() {
        for way in [Way::Up, Way::Down, Way::Left, Way::Right] {
            if matches!(way, Way::Left | Way::Right) && matches!(h.what, What::Slider | What::Choice) {
                continue;
            }
            if let Some(n) = next(hits, h, way)
                && seen.insert(&n.id)
            {
                open.push(n);
            }
        }
    }
    for h in can.iter().filter(|h| !seen.contains(h.id.as_str())) {
        say(
            true,
            page,
            h.line,
            format!(
                "{}: the arrow keys never get there; give a neighbour down={} or the like",
                name(h),
                h.id
            ),
        );
    }
}

/// A shape at half its size and place.
fn half(mut p: crate::paint::Prim) -> crate::paint::Prim {
    p.at = p.at.map(|v| v * 0.5);
    p.form[3] *= 0.5;
    for i in 0..3 {
        p.soft[i] *= 0.5;
    }
    if p.shape() == crate::paint::RING {
        p.part[2] *= 0.5;
    } else if p.shape() != crate::paint::PICTURE {
        p.part[0] *= 0.5;
        p.part[1] *= 0.5;
        p.part[3] *= 0.5;
    }
    p.clip = p.clip.map(|v| v * 0.5);
    p.run[0] *= 2.0;
    p.run[1] *= 2.0;
    p.edge[0] *= 0.5;
    p.edge[1] *= 0.5;
    p
}
