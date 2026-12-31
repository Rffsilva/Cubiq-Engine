//! Script problems written so they can be fixed in one try: where (line,
//! column, the source line with a caret), what (in plain words, with the
//! Luau message kept), and how (a hint, a "did you mean").
//!
//! Everything here is static: a small Luau tokenizer, block matching for
//! missing `end`s, and cheap checks of `game.*` calls against the API and
//! of names against the project ([`Known`]). Nothing runs.

use std::collections::{HashMap, HashSet};

use crate::{EVENTS, GAME_FUNCTIONS, Problem, Script};

// ---------------------------------------------------------------- problems

impl Problem {
    /// A problem without a place yet.
    pub fn new(script: &str, severity: &str, code: &str, message: impl Into<String>) -> Self {
        Self {
            script: script.to_string(),
            line: None,
            col: None,
            severity: severity.to_string(),
            code: code.to_string(),
            message: message.into(),
            hint: None,
            snippet: None,
        }
    }

    /// One line: `scripts/main.luau:3:5: error[unknown-function] game.hdu
    /// does not exist; did you mean game.hud? (hint: ...)`.
    pub fn text(&self) -> String {
        let mut at = format!("scripts/{}.luau", self.script);
        if let Some(l) = self.line {
            at += &format!(":{l}");
            if let Some(c) = self.col {
                at += &format!(":{c}");
            }
        }
        let mut s = format!("{at}: {}[{}] {}", self.severity, self.code, self.message);
        if let Some(h) = &self.hint {
            s += &format!(" (hint: {h})");
        }
        s
    }
}

/// What a project and its world have, to check names in scripts against.
/// A list left `None` is not checked.
#[derive(Clone, Debug, Default)]
pub struct Known {
    /// The world the entities are from (for messages).
    pub world: Option<String>,
    /// Entities placed in the world: (name, kind). Unnamed ones may be left out.
    pub entities: Option<Vec<(String, String)>>,
    /// Script names (for `require` and `script =` fields).
    pub scripts: Option<Vec<String>>,
    pub cutscenes: Option<Vec<String>>,
    /// Effects, built-in ones included.
    pub effects: Option<Vec<String>>,
    /// Effects written in Flare, and sets of them, with the built-in ones.
    pub flares: Option<Vec<String>>,
    pub flare_sets: Option<Vec<String>>,
    /// Sounds, built-in ones included.
    pub sounds: Option<Vec<String>>,
    /// Rigs, built-in ones included.
    pub rigs: Option<Vec<String>>,
    /// Prefabs (for `model =` fields).
    pub prefabs: Option<Vec<String>>,
}

/// [`check`](crate::check), and also check names in string literals
/// (entities, triggers, cutscenes, effects, sounds, rigs, prefabs, scripts)
/// against what `known` lists.
pub fn check_with(scripts: &[Script], known: &Known) -> Vec<Problem> {
    let lua = mlua::Lua::new();
    let lexed: Vec<Vec<Token>> = scripts.iter().map(|s| lex(&s.source)).collect();
    let mut spawned = Vec::new();
    for t in &lexed {
        spawned_names(t, &mut spawned);
    }
    let mut out = Vec::new();
    for (s, toks) in scripts.iter().zip(&lexed) {
        let chunk = crate::runtime::chunk_name(&s.name);
        if let Err(e) = lua.load(&s.source).set_name(format!("={chunk}")).into_function() {
            out.push(syntax_problem(s, toks, &e.to_string()));
            continue;
        }
        let mut cx = Cx {
            script: s,
            toks,
            known,
            spawned: &spawned,
            out: &mut out,
        };
        check_game_uses(&mut cx);
        check_globals(&mut cx);
        check_trigger_names(&mut cx);
        check_require(&mut cx);
    }
    out
}

// ------------------------------------------------------------ suggestions

/// Edit distance; swapping two neighbours counts as one edit.
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let w = b.len() + 1;
    let mut d = vec![0usize; (a.len() + 1) * w];
    for i in 0..=a.len() {
        d[i * w] = i;
    }
    for (j, v) in d.iter_mut().enumerate().take(w) {
        *v = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (d[(i - 1) * w + j] + 1)
                .min(d[i * w + j - 1] + 1)
                .min(d[(i - 1) * w + j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(d[(i - 2) * w + j - 2] + 1);
            }
            d[i * w + j] = v;
        }
    }
    d[a.len() * w + b.len()]
}

/// Up to three of `candidates` close to `word` (by edit distance, or one
/// containing the other), best first.
pub fn suggest<'a>(word: &str, candidates: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let w = word.to_lowercase();
    let limit = match w.chars().count() {
        0..=3 => 1,
        4..=6 => 2,
        _ => 3,
    };
    let mut scored: Vec<(usize, &str)> = candidates
        .into_iter()
        .filter(|c| *c != word)
        .filter_map(|c| {
            let lc = c.to_lowercase();
            let d = distance(&w, &lc);
            if d <= limit {
                Some((d, c))
            } else if w.len() >= 3 && lc.len() >= 3 && (lc.contains(&w) || w.contains(&lc)) {
                Some((limit + 1, c))
            } else {
                None
            }
        })
        .collect();
    scored.sort();
    scored.dedup_by(|a, b| a.1 == b.1);
    scored.into_iter().take(3).map(|s| s.1).collect()
}

/// "; did you mean X?" or "; did you mean X or Y?", or "".
fn did_you_mean(list: &[String]) -> String {
    match list {
        [] => String::new(),
        [a] => format!("; did you mean {a}?"),
        [rest @ .., last] => format!("; did you mean {} or {last}?", rest.join(", ")),
    }
}

/// Names people reach for that the API spells differently.
const FUNCTION_ALIASES: &[(&str, &str)] = &[
    ("print", "log"),
    ("say", "broadcast"),
    ("chat", "broadcast"),
    ("message", "tell"),
    ("send", "tell"),
    ("wait", "after"),
    ("delay", "after"),
    ("timer", "after"),
    ("interval", "every"),
    ("destroy", "remove"),
    ("delete", "remove"),
    ("despawn", "remove"),
    ("kill", "remove"),
    ("get_prop", "prop"),
    ("getprop", "prop"),
    ("get", "prop"),
    ("set", "set_prop"),
    ("setprop", "set_prop"),
    ("teleport", "move"),
    ("set_pos", "move"),
    ("setpos", "move"),
    ("goto", "walk_to"),
    ("move_to", "walk_to"),
    ("text", "hud"),
    ("show", "hud"),
    ("ui", "hud"),
    ("play_sound", "sound"),
    ("particles", "effect"),
    ("emit", "effect"),
    ("vfx", "flare"),
    ("stop_flare", "flare_stop"),
    ("set_flares", "flare_set"),
    ("get_entity", "entity"),
    ("find_entity", "find"),
    ("get_players", "players"),
    ("animate", "play"),
    ("anim", "play"),
    ("set_play_speed", "play_speed"),
    ("clip_speed", "play_speed"),
    ("hitstop", "play_speed"),
    ("ik", "reach"),
    ("reach_for", "reach"),
    ("touch", "reach"),
    ("look", "look_at"),
    ("head_look", "look_at"),
    ("foot_ik", "feet"),
    ("plant_feet", "feet"),
    ("change_model", "set_model"),
    ("swap_model", "set_model"),
    ("set_body", "set_model"),
    ("face", "set_model"),
    ("set_face", "set_model"),
    ("set_colours", "set_colors"),
    ("recolor", "set_colors"),
    ("recolour", "set_colors"),
    ("tint", "set_colors"),
    ("colours", "colors"),
    ("bend_part", "bend"),
    ("pose_part", "bend"),
    ("squash", "smear"),
    ("stretch", "smear"),
    ("on_twos", "drawn"),
    ("set_drawn", "drawn"),
    ("camera_shake", "shake"),
    ("screen_shake", "shake"),
    ("shake_camera", "shake"),
    ("connect", "on"),
    ("listen", "on"),
    ("now", "time"),
    ("rand", "random"),
    ("set_voxel", "fill"),
    ("place", "fill"),
    ("create", "spawn"),
    ("new", "spawn"),
    ("line_of_sight", "can_see"),
    ("sees", "can_see"),
];

const EVENT_ALIASES: &[(&str, &str)] = &[
    ("touch", "enter"),
    ("touched", "enter"),
    ("collide", "enter"),
    ("trigger", "enter"),
    ("enter_trigger", "enter"),
    ("leave_trigger", "exit"),
    ("update", "tick"),
    ("frame", "tick"),
    ("step", "tick"),
    ("player_join", "join"),
    ("player_joined", "join"),
    ("connect", "join"),
    ("player_leave", "leave"),
    ("disconnect", "leave"),
    ("quit", "leave"),
    ("arrived", "arrive"),
    ("reached", "arrive"),
    ("blocked", "stuck"),
    ("broke", "break"),
];

fn function_suggestions(f: &str) -> Vec<String> {
    let mut out: Vec<String> = FUNCTION_ALIASES
        .iter()
        .filter(|a| a.0 == f.to_lowercase())
        .map(|a| format!("game.{}", a.1))
        .collect();
    for s in suggest(f, GAME_FUNCTIONS.iter().copied()) {
        let s = format!("game.{s}");
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out.truncate(3);
    out
}

fn event_suggestions(ev: &str) -> Vec<String> {
    let mut out: Vec<String> = EVENT_ALIASES
        .iter()
        .filter(|a| a.0 == ev.to_lowercase())
        .map(|a| format!("'{}'", a.1))
        .collect();
    for s in suggest(ev, EVENTS.iter().copied()) {
        let s = format!("'{s}'");
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out.truncate(3);
    out
}

/// A list for a message: "a, b, c" or "a, b, ... (40 in all)".
fn short_list(names: &[String]) -> String {
    if names.is_empty() {
        return "none".into();
    }
    const MAX: usize = 12;
    if names.len() <= MAX {
        names.join(", ")
    } else {
        format!("{}, ... ({} in all)", names[..MAX].join(", "), names.len())
    }
}

// ------------------------------------------------------------- tokenizer

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Name,
    Keyword,
    /// A quoted or long string; `value` is its contents.
    Str,
    /// A backtick string (its value is not known statically).
    Interp,
    Num,
    Op,
}

#[derive(Clone, Debug)]
pub(crate) struct Token {
    pub kind: Kind,
    pub text: String,
    pub value: String,
    pub line: u32,
    /// 1-based, in characters.
    pub col: u32,
    /// Strings: whether the closing quote was found.
    pub closed: bool,
}

impl Token {
    fn is(&self, text: &str) -> bool {
        matches!(self.kind, Kind::Op | Kind::Keyword) && self.text == text
    }
    fn width(&self) -> usize {
        self.text.lines().next().map(|l| l.chars().count()).unwrap_or(1).max(1)
    }
}

const KEYWORDS: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local", "nil", "not", "or", "repeat", "return",
    "then", "true", "until", "while",
];

const OPS: &[&str] = &[
    "...", "//=", "..=", "==", "~=", "<=", ">=", "..", "::", "->", "+=", "-=", "*=", "/=", "%=", "^=", "//", "!=", "&&", "||",
];

struct Lexer {
    c: Vec<char>,
    i: usize,
    line: u32,
    col: u32,
}

impl Lexer {
    fn peek(&self, n: usize) -> Option<char> {
        self.c.get(self.i + n).copied()
    }
    fn bump(&mut self) -> Option<char> {
        let ch = self.c.get(self.i).copied()?;
        self.i += 1;
        if ch == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(ch)
    }
    /// At `[` (or `[=`...): the level of a long bracket `[==[`, if it is one.
    fn long_bracket(&self) -> Option<usize> {
        if self.peek(0) != Some('[') {
            return None;
        }
        let mut n = 1;
        while self.peek(n) == Some('=') {
            n += 1;
        }
        (self.peek(n) == Some('[')).then_some(n - 1)
    }
    /// Read a long bracket of `level` (positioned at its `[`); its contents
    /// and whether it was closed.
    fn read_long(&mut self, level: usize) -> (String, bool) {
        for _ in 0..level + 2 {
            self.bump();
        }
        let mut s = String::new();
        loop {
            match self.peek(0) {
                None => return (s, false),
                Some(']') => {
                    let mut n = 1;
                    while self.peek(n) == Some('=') {
                        n += 1;
                    }
                    if n - 1 == level && self.peek(n) == Some(']') {
                        for _ in 0..level + 2 {
                            self.bump();
                        }
                        return (s, true);
                    }
                    s.push(']');
                    self.bump();
                }
                Some(ch) => {
                    s.push(ch);
                    self.bump();
                }
            }
        }
    }
}

/// Split Luau source into tokens (comments dropped). Never fails: broken
/// input gives tokens as far as they make sense.
pub(crate) fn lex(src: &str) -> Vec<Token> {
    let mut lx = Lexer {
        c: src.chars().collect(),
        i: 0,
        line: 1,
        col: 1,
    };
    let mut out = Vec::new();
    while let Some(ch) = lx.peek(0) {
        let (line, col, start) = (lx.line, lx.col, lx.i);
        if ch.is_whitespace() {
            lx.bump();
            continue;
        }
        if ch == '-' && lx.peek(1) == Some('-') {
            lx.bump();
            lx.bump();
            if let Some(level) = lx.long_bracket() {
                lx.read_long(level);
            } else {
                while lx.peek(0).is_some_and(|c| c != '\n') {
                    lx.bump();
                }
            }
            continue;
        }
        let tok = |kind: Kind, value: String, closed: bool, lx: &Lexer| Token {
            kind,
            text: lx.c[start..lx.i].iter().collect(),
            value,
            line,
            col,
            closed,
        };
        if let Some(level) = lx.long_bracket() {
            let (v, closed) = lx.read_long(level);
            out.push(tok(Kind::Str, v, closed, &lx));
        } else if ch == '"' || ch == '\'' {
            lx.bump();
            let mut v = String::new();
            let mut closed = false;
            while let Some(c) = lx.peek(0) {
                if c == ch {
                    lx.bump();
                    closed = true;
                    break;
                }
                if c == '\n' {
                    break;
                }
                lx.bump();
                if c == '\\' {
                    match lx.bump() {
                        Some('n') => v.push('\n'),
                        Some('t') => v.push('\t'),
                        Some(o) => v.push(o),
                        None => break,
                    }
                } else {
                    v.push(c);
                }
            }
            out.push(tok(Kind::Str, v, closed, &lx));
        } else if ch == '`' {
            lx.bump();
            let mut depth = 0;
            let mut closed = false;
            while let Some(c) = lx.bump() {
                match c {
                    '\\' => {
                        lx.bump();
                    }
                    '{' => depth += 1,
                    '}' if depth > 0 => depth -= 1,
                    '`' if depth == 0 => {
                        closed = true;
                        break;
                    }
                    _ => {}
                }
            }
            out.push(tok(Kind::Interp, String::new(), closed, &lx));
        } else if ch.is_ascii_digit() || (ch == '.' && lx.peek(1).is_some_and(|c| c.is_ascii_digit())) {
            let hex = ch == '0' && matches!(lx.peek(1), Some('x' | 'X'));
            while let Some(c) = lx.peek(0) {
                let exp_sign = !hex && (c == '+' || c == '-') && matches!(lx.c.get(lx.i.wrapping_sub(1)), Some('e' | 'E'));
                if c.is_alphanumeric() || c == '_' || c == '.' || exp_sign {
                    lx.bump();
                } else {
                    break;
                }
            }
            out.push(tok(Kind::Num, String::new(), true, &lx));
        } else if ch.is_alphabetic() || ch == '_' {
            while lx.peek(0).is_some_and(|c| c.is_alphanumeric() || c == '_') {
                lx.bump();
            }
            let text: String = lx.c[start..lx.i].iter().collect();
            let kind = if KEYWORDS.contains(&text.as_str()) {
                Kind::Keyword
            } else {
                Kind::Name
            };
            out.push(tok(kind, String::new(), true, &lx));
        } else {
            let len = OPS
                .iter()
                .find(|op| op.chars().enumerate().all(|(k, oc)| lx.peek(k) == Some(oc)))
                .map(|op| op.len())
                .unwrap_or(1);
            for _ in 0..len {
                lx.bump();
            }
            out.push(tok(Kind::Op, String::new(), true, &lx));
        }
    }
    out
}

// ------------------------------------------------------------- snippets

/// The source line with a caret under columns `col..col + width`:
///
/// ```text
///   3 |     game.hdu(who, "hi")
///     |          ^^^
/// ```
pub(crate) fn snippet(src: &str, line: u32, col: Option<u32>, width: usize) -> Option<String> {
    let text = src.lines().nth(line.checked_sub(1)? as usize)?;
    let shown: String = text.replace('\t', "    ");
    let shown = if shown.chars().count() > 160 {
        format!("{}...", shown.chars().take(160).collect::<String>())
    } else {
        shown
    };
    let num = line.to_string();
    let pad = " ".repeat(num.len());
    let mut s = format!("{num} | {}", shown.trim_end());
    if let Some(col) = col {
        let before: usize = text
            .chars()
            .take(col.saturating_sub(1) as usize)
            .map(|c| if c == '\t' { 4 } else { 1 })
            .sum();
        s += &format!("\n{pad} | {}{}", " ".repeat(before), "^".repeat(width.clamp(1, 80)));
    }
    Some(s)
}

fn indent_of(line: &str) -> u32 {
    line.chars()
        .take_while(|c| c.is_whitespace())
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum()
}

// ------------------------------------------------------- block structure

/// Does the keyword at `toks[i]` open a block closed by `end`/`until`?
/// (`if` used as an expression, `x = if a then b else c`, does not.)
pub(crate) fn opens_block(toks: &[Token], i: usize) -> bool {
    let t = &toks[i];
    if t.kind != Kind::Keyword {
        return false;
    }
    match t.text.as_str() {
        "function" | "do" | "repeat" => true,
        "if" => !i.checked_sub(1).is_some_and(|p| {
            let p = &toks[p];
            (p.kind == Kind::Op && !matches!(p.text.as_str(), ")" | "]" | "}" | ";"))
                || (p.kind == Kind::Keyword && matches!(p.text.as_str(), "return" | "and" | "or" | "not"))
        }),
        _ => false,
    }
}

fn closes_block(t: &Token) -> bool {
    t.kind == Kind::Keyword && (t.text == "end" || t.text == "until")
}

#[derive(Clone, Debug)]
struct Open {
    kw: String,
    line: u32,
    indent: u32,
}

#[derive(Default, Debug)]
struct Blocks {
    /// A block whose `end` seems missing: it, the `end` that closed it
    /// instead and the block that `end` lines up with.
    missing_end: Option<(Open, u32, Open)>,
    /// An `end` that closes a block but sits deeper than it (one too many?).
    deep_end: Option<(u32, Open)>,
    /// The first `end` with nothing to close.
    stray_end: Option<u32>,
    /// Blocks still open at the end of the file, outermost first.
    open: Vec<Open>,
}

fn blocks(toks: &[Token], lines: &[&str]) -> Blocks {
    let indent = |l: u32| lines.get(l as usize - 1).map(|s| indent_of(s)).unwrap_or(0);
    let mut b = Blocks::default();
    let mut stack: Vec<Open> = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        if opens_block(toks, i) {
            stack.push(Open {
                kw: t.text.clone(),
                line: t.line,
                indent: indent(t.line),
            });
        } else if closes_block(t) {
            let ei = indent(t.line);
            let Some(top) = stack.pop() else {
                b.stray_end.get_or_insert(t.line);
                continue;
            };
            if top.line == t.line {
                continue;
            }
            if top.indent > ei
                && b.missing_end.is_none()
                && let Some(m) = stack.iter().rev().find(|o| o.indent == ei)
            {
                b.missing_end = Some((top.clone(), t.line, m.clone()));
            } else if top.indent < ei && b.deep_end.is_none() {
                b.deep_end = Some((t.line, top.clone()));
            }
        }
    }
    b.open = stack;
    b
}

fn closer_of(kw: &str) -> &'static str {
    if kw == "repeat" { "until" } else { "end" }
}

// ---------------------------------------------------------- syntax errors

/// A syntax error from Luau, made plain: place, caret, plain words, a hint.
fn syntax_problem(s: &Script, toks: &[Token], err: &str) -> Problem {
    let chunk = crate::runtime::chunk_name(&s.name);
    let (line, luau) = crate::split_error(&chunk, err);
    let lines: Vec<&str> = s.source.lines().collect();
    let mut p = Problem::new(&s.name, "error", "syntax", luau.clone());
    p.line = line;
    let got = luau
        .split_once("got ")
        .map(|(_, g)| g.split(';').next().unwrap_or(g).trim().trim_matches('\'').to_string());
    // Where on the line: the token Luau complains about.
    let mut width = 1;
    if let Some(l) = line {
        let on_line: Vec<&Token> = toks.iter().filter(|t| t.line == l).collect();
        let found = if luau.starts_with("Malformed string") {
            on_line
                .iter()
                .find(|t| t.kind == Kind::Str && !t.closed)
                .or(on_line.iter().find(|t| t.kind == Kind::Str))
        } else if let Some(op) = luau.strip_prefix("Unexpected '").and_then(|r| r.split('\'').next()) {
            on_line.iter().find(|t| t.text == op)
        } else if let Some(g) = got.as_deref().filter(|g| *g != "<eof>") {
            on_line.iter().find(|t| t.text == g)
        } else if got.as_deref() == Some("<eof>") {
            on_line.last()
        } else {
            on_line.first()
        };
        if let Some(t) = found {
            p.col = Some(t.col);
            width = t.width();
            if got.as_deref() == Some("<eof>") {
                p.col = Some(t.col + t.width() as u32);
                width = 1;
            }
        }
        p.snippet = snippet(&s.source, l, p.col, width);
    }
    let b = blocks(toks, &lines);
    let (plain, mut hint) = plain_syntax(&luau);
    // Missing or extra `end`: point at the block by indentation.
    let about_blocks = luau.contains("Expected 'end'")
        || luau.contains("Expected 'until'")
        || luau.contains("got <eof>")
        || luau.contains("got ')'")
        || luau.contains("got '}'")
        || luau.contains("got ']'")
        || luau.contains("got 'else")
        || luau.contains("got 'elseif'")
        || luau.contains("got 'until'");
    if luau.contains("got 'end'") && luau.starts_with("Expected <eof>") {
        hint = Some(match (&b.deep_end, b.missing_end.is_some()) {
            (Some((l, o)), false) => format!(
                "the `end` on line {l} closes the `{}` from line {} but is indented deeper: it is probably one `end` too many; remove it",
                o.kw, o.line
            ),
            _ => "remove this `end`, or find the block above that was closed early: every `function`, `if` and `do` (of `for`/`while`) takes exactly one `end`".into(),
        });
    } else if about_blocks {
        if let Some((o, end_line, m)) = b.missing_end.as_ref().filter(|m| line.is_none_or(|l| m.0.line <= l)) {
            hint = Some(format!(
                "the `{}` on line {} seems to have no `{}`: the `end` on line {end_line} lines up with the `{}` on line {}, so add an `{}` for the `{}` (line {}: `{}`)",
                o.kw,
                o.line,
                closer_of(&o.kw),
                m.kw,
                m.line,
                closer_of(&o.kw),
                o.kw,
                o.line,
                lines.get(o.line as usize - 1).map(|l| l.trim()).unwrap_or("")
            ));
        } else if let Some(o) = b.open.last() {
            hint = Some(format!(
                "the `{}` on line {} is never closed: add `{}` (line {}: `{}`)",
                o.kw,
                o.line,
                closer_of(&o.kw),
                o.line,
                lines.get(o.line as usize - 1).map(|l| l.trim()).unwrap_or("")
            ));
        }
    }
    p.message = if plain == luau { luau } else { format!("{plain} (Luau: {luau})") };
    p.hint = hint;
    p
}

/// Luau's syntax message in plain words, and a hint.
fn plain_syntax(m: &str) -> (String, Option<String>) {
    let h = |s: &str| Some(s.to_string());
    if let Some(rest) = m.strip_prefix("Expected 'end' (to close '") {
        let kw = rest.split('\'').next().unwrap_or("block");
        let at = rest
            .split_once(" at ")
            .map(|(_, a)| a.split(')').next().unwrap_or(a).to_string())
            .unwrap_or_default();
        return (
            format!("the `{kw}` at {at} has no `end`"),
            h("add `end` where the block should stop"),
        );
    }
    if m.starts_with("Expected <eof>, got 'end'") {
        return ("this `end` has nothing to close".into(), None);
    }
    if m.starts_with("Expected <eof>") {
        return (
            "the script should end here: is there code after a `return`, or an `end` too many above?".into(),
            h("`return` must be the last statement of its block"),
        );
    }
    if m.starts_with("Malformed string") {
        return (
            "this string is not closed".into(),
            h("add the closing quote on the same line; use [[...]] for text over several lines"),
        );
    }
    if m.starts_with("Incomplete statement") {
        return (
            "this line does nothing: a statement must be an assignment (`x = 1`) or a call (`f()`)".into(),
            h("to assign, write `=` (not `==`); to call a function, add `(...)`; a value alone (`a.b`) is not a statement"),
        );
    }
    if m.contains("when parsing if statement") && m.starts_with("Expected 'then'") {
        return (
            "`then` is missing after the `if` condition".into(),
            h("write `if <condition> then ... end`"),
        );
    }
    if m.contains("when parsing for loop") && m.starts_with("Expected 'do'") {
        return (
            "`do` is missing after the `for` header".into(),
            h("write `for i = 1, 10 do ... end`"),
        );
    }
    if m.contains("when parsing while loop") && m.starts_with("Expected 'do'") {
        return (
            "`do` is missing after the `while` condition".into(),
            h("write `while <condition> do ... end`"),
        );
    }
    if m.starts_with("Expected ',' after table constructor element") {
        return (
            "table fields need a comma between them".into(),
            h("write `{a = 1, b = 2}`; a missing comma at the end of the line above is common"),
        );
    }
    if m.starts_with("Unexpected '!='") {
        return ("Luau writes 'not equal' as `~=`".into(), h("replace `!=` with `~=`"));
    }
    if m.starts_with("Unexpected '&&'") {
        return ("Luau writes 'and' as `and`".into(), h("replace `&&` with `and`"));
    }
    if m.starts_with("Unexpected '||'") {
        return ("Luau writes 'or' as `or`".into(), h("replace `||` with `or`"));
    }
    if m.starts_with("Expected identifier when parsing expression, got ')'") {
        return (
            "a `)` where a value was expected: a block inside this call is still open, or an argument is missing".into(),
            None,
        );
    }
    if m.starts_with("Expected identifier when parsing expression, got <eof>") {
        return ("the file ends in the middle of an expression".into(), None);
    }
    if m.starts_with("Expected identifier when parsing expression, got '='") {
        return (
            "a value is missing before `=`".into(),
            h("`==` compares, `=` assigns; `x = = 1` has one `=` too many"),
        );
    }
    if m.contains("continue statement must be inside a loop") {
        return (
            "`continue` is only allowed inside a loop".into(),
            h("use `return` to leave a function early"),
        );
    }
    if m.starts_with("Expected ')' (to close '(") {
        return ("a `(` is never closed".into(), h("add the missing `)`"));
    }
    if m.starts_with("Expected '}' (to close '{") {
        return ("a `{` is never closed".into(), h("add the missing `}`"));
    }
    (m.to_string(), None)
}

// -------------------------------------------------------- static checks

struct Cx<'a> {
    script: &'a Script,
    toks: &'a [Token],
    known: &'a Known,
    /// (name, kind) of entities scripts spawn with literal names.
    spawned: &'a [(String, String)],
    out: &'a mut Vec<Problem>,
}

impl Cx<'_> {
    fn push(&mut self, at: &Token, width: usize, severity: &str, code: &str, message: String, hint: Option<String>) {
        let mut p = Problem::new(&self.script.name, severity, code, message);
        p.line = Some(at.line);
        p.col = Some(at.col);
        p.hint = hint;
        p.snippet = snippet(&self.script.source, at.line, Some(at.col), width);
        self.out.push(p);
    }
    fn world(&self) -> String {
        self.known.world.as_ref().map(|w| format!(" in world '{w}'")).unwrap_or_default()
    }
}

/// What a parameter of a `game.*` function takes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Want {
    Num,
    Str,
    Fun,
    Tab,
    /// A position: a table `{x, y, z}` (or a vector).
    Pos,
    /// An entity id (a number).
    Ent,
    Any,
}

type Param = (&'static str, Want, bool);

/// One argument of a `game.*` function, as [`function_args`] lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arg {
    pub name: &'static str,
    /// "number", "string", "function", "table", "position", "entity" or
    /// "any".
    pub takes: &'static str,
    pub optional: bool,
}

/// The arguments of a `game.*` function, in order; `None` when they are
/// not written down (functions that take any number of them).
pub fn function_args(f: &str) -> Option<Vec<Arg>> {
    let takes = |w: Want| match w {
        Want::Num => "number",
        Want::Str => "string",
        Want::Fun => "function",
        Want::Tab => "table",
        Want::Pos => "position",
        Want::Ent => "entity",
        Want::Any => "any",
    };
    let args = signature(f)?;
    Some(
        args.iter()
            .map(|&(name, want, optional)| Arg {
                name,
                takes: takes(want),
                optional,
            })
            .collect(),
    )
}

/// Parameters of each `game.*` function: (name, what it takes, optional).
/// Functions not listed (or variadic like `log`) are not checked.
fn signature(f: &str) -> Option<&'static [Param]> {
    use Want::*;
    Some(match f {
        "on" => &[("event", Str, false), ("fn", Fun, false)],
        "after" | "every" => &[("seconds", Num, false), ("fn", Fun, false)],
        "cancel" => &[("id", Num, false)],
        "time" | "tick" | "players" | "clock" | "path_budget" | "limits" | "paused" => &[],
        "pause" => &[("on", Any, false), ("opts", Tab, true)],
        "preload" => &[("lists", Tab, false)],
        "set_limits" => &[("settings", Tab, false)],
        "set_path_budget" => &[("squares", Num, false)],
        "random" => &[("a", Num, true), ("b", Num, true)],
        "broadcast" => &[("text", Str, false)],
        "tell" => &[("player", Ent, false), ("text", Str, false)],
        "hud" => &[("player", Ent, false), ("text", Str, true)],
        "sound" => &[
            ("name", Str, false),
            ("pos", Pos, true),
            ("volume", Num, true),
            ("material", Str, true),
            ("group", Str, true),
        ],
        "sound_to" => &[
            ("player", Ent, false),
            ("name", Str, false),
            ("volume", Num, true),
            ("group", Str, true),
        ],
        "set_volume" => &[("player", Ent, true), ("levels", Tab, false)],
        "volume" => &[("player", Ent, false)],
        "track" => &[("name", Str, false), ("player", Ent, true), ("value", Num, true)],
        "ask" => &[
            ("persona", Str, false),
            ("player", Ent, true),
            ("text", Str, false),
            ("fn", Fun, false),
        ],
        "effect" => &[
            ("name", Str, false),
            ("pos", Pos, false),
            ("dir", Pos, true),
            ("material", Str, true),
        ],
        "cutscene" => &[("player", Ent, true), ("name", Str, false)],
        "stop_cutscene" => &[("player", Ent, true)],
        "entity" | "remove" | "stop" | "walking" => &[("id", Ent, false)],
        "find" => &[("name", Str, false)],
        "entities" => &[("kind", Str, true)],
        "near" => &[("pos", Pos, false), ("radius", Num, false), ("kind", Str, true)],
        "spawn" => &[("def", Tab, false)],
        "move" => &[("id", Ent, false), ("pos", Pos, false), ("yaw", Num, true)],
        "impulse" => &[("id", Ent, false), ("push", Pos, false), ("at", Pos, true)],
        "set_body" => &[("id", Ent, false), ("body", Any, true)],
        "body" => &[("id", Ent, false)],
        "set_vehicle" => &[("id", Ent, false), ("vehicle", Any, true)],
        "limp" => &[("id", Ent, false), ("how", Any, true)],
        "vehicle" | "seat" | "limp_info" => &[("id", Ent, false)],
        "drive" => &[("id", Ent, false), ("how", Tab, true)],
        "sit" => &[("id", Ent, false), ("on", Ent, false), ("how", Tab, true)],
        "stand" => &[("id", Ent, false), ("pos", Pos, true)],
        "joint" => &[("joint", Tab, false)],
        "set_joint" => &[("joint", Num, false), ("change", Tab, false)],
        "joint_info" | "remove_joint" => &[("joint", Num, false)],
        "joints" => &[("id", Ent, true)],
        "push" => &[("id", Ent, false), ("name", Str, false), ("how", Tab, true)],
        "set_velocity" => &[("id", Ent, false), ("velocity", Pos, true), ("spin", Pos, true)],
        "set_physics" => &[("settings", Tab, true)],
        "prop" => &[("id", Ent, false), ("key", Str, false)],
        "set_prop" => &[("id", Ent, false), ("key", Str, false), ("value", Any, true)],
        "play" => &[("id", Ent, false), ("clip", Str, true), ("options", Tab, true)],
        "clips" => &[("entity_or_rig", Any, false)],
        "play_speed" => &[("id", Ent, false), ("speed", Num, true)],
        "reach" => &[("id", Ent, false), ("part", Str, false), ("target", Any, true), ("opts", Tab, true)],
        "look_at" => &[("id", Ent, false), ("part", Str, true), ("target", Any, true), ("opts", Tab, true)],
        "set_model" => &[("id", Ent, false), ("model", Str, true), ("opts", Tab, true)],
        "set_colors" => &[("id", Ent, false), ("colors", Tab, true)],
        "colors" => &[("id", Ent, false)],
        "color_names" => &[("model", Str, false)],
        "bend" => &[("id", Ent, false), ("part", Str, false), ("opts", Tab, true)],
        "smear" => &[("id", Ent, false), ("opts", Tab, true)],
        "drawn" => &[("id", Ent, false), ("fps", Num, true)],
        "feet" => &[("id", Ent, false), ("on", Any, true), ("opts", Tab, true)],
        "rig" => &[("id", Ent, false), ("name", Str, true)],
        "voxel" => &[("pos", Pos, false)],
        "ground" => &[("x", Num, false), ("z", Num, false)],
        "raycast" => &[("from", Pos, false), ("dir", Pos, false), ("max", Num, true)],
        "dig" => &[("pos", Pos, false), ("radius", Num, false)],
        "fill" => &[("pos", Pos, false), ("radius", Num, false), ("material", Any, true)],
        "box" => &[("min", Pos, false), ("max", Pos, false), ("material", Any, true)],
        "collapse" | "collapse_check" => &[("building", Tab, false)],
        "strike" | "strike_check" => &[("blow", Tab, false)],
        "set_breaking" => &[("rules", Tab, true)],
        "breaking" => &[],
        "stamp" => &[("prefab", Str, false), ("pos", Pos, false), ("turn", Num, true)],
        "hold" => &[("player", Ent, true), ("model", Str, true), ("arm", Str, true), ("how", Tab, true)],
        "swing" => &[("player", Ent, true)],
        "aim" => &[("player", Ent, false), ("how", Tab, true)],
        "block_cursor" => &[("player", Ent, true), ("size", Num, true), ("reach", Num, true)],
        "block_progress" => &[("player", Ent, true), ("done", Num, true)],
        "set_movement" => &[("settings", Tab, true), ("id", Ent, true)],
        "movement" => &[("id", Ent, true)],
        "held" => &[("player", Ent, false), ("button", Str, false)],
        "launch" => &[("id", Ent, false), ("velocity", Pos, false)],
        "set_motion" => &[("id", Ent, false), ("settings", Tab, true)],
        "motion" => &[("id", Ent, false)],
        "set_camera" => &[("settings", Tab, true), ("player", Ent, true)],
        "shake" => &[
            ("player", Ent, true),
            ("strength", Num, false),
            ("seconds", Num, false),
            ("options", Tab, true),
        ],
        "camera" => &[("player", Ent, false)],
        "set_pointer" => &[("settings", Tab, true), ("player", Ent, true)],
        "pointer" => &[("player", Ent, false)],
        "set_inventory" => &[("player", Ent, true), ("on", Any, false)],
        "set_keys" | "set_pad" => &[("settings", Tab, true), ("player", Ent, true)],
        "pad" => &[("player", Ent, true)],
        "device" => &[("player", Ent, false)],
        "prompt" => &[("player", Ent, false), ("control", Str, false)],
        "label" => &[("id", Ent, false), ("text", Str, true), ("opts", Tab, true)],
        "float_text" => &[("at", Any, false), ("text", Any, false), ("opts", Tab, true)],
        "beam" => &[("from", Any, false), ("to", Any, false), ("opts", Tab, true)],
        "ring" => &[("at", Any, false), ("radius", Num, false), ("opts", Tab, true)],
        "light" => &[("at", Any, false), ("radius", Num, true), ("opts", Tab, true)],
        "unmark" => &[("id", Num, false)],
        "follow_effect" => &[("name", Str, false), ("id", Ent, false), ("opts", Tab, true)],
        "marks" => &[],
        "flare" => &[("name", Str, false), ("where", Any, false), ("opts", Tab, true)],
        "flare_stop" => &[("id", Num, false)],
        "flare_set" => &[("id", Ent, false), ("name", Str, true), ("opts", Tab, true)],
        "keys" => &[("player", Ent, true)],
        "quit" | "leave" => &[("player", Ent, true)],
        "host" => &[("opts", Tab, true)],
        "hosting" | "stop_hosting" | "nearby" => &[],
        "join" => &[
            ("player", Ent, false),
            ("address", Str, false),
            ("key", Str, true),
            ("opts", Tab, true),
        ],
        "play_together" => &[("player", Ent, true), ("opts", Tab, true)],
        "path" => &[("from", Pos, false), ("to", Pos, false), ("opts", Tab, true)],
        "walk_to" => &[("id", Ent, false), ("pos", Pos, false), ("opts", Tab, true)],
        "follow" => &[
            ("id", Ent, false),
            ("target", Ent, false),
            ("distance", Num, true),
            ("opts", Tab, true),
        ],
        "can_see" => &[("a", Any, false), ("b", Any, false)],
        "set_time_of_day" => &[("hour", Num, false), ("day_minutes", Num, true), ("player", Ent, true)],
        "time_of_day" => &[("player", Ent, true)],
        "set_lighting" => &[("settings", Tab, true), ("player", Ent, true)],
        "set_look" => &[("name", Str, true), ("opts", Tab, true)],
        "look" => &[("player", Ent, true)],
        "time_scale" => &[("scale", Num, true), ("opts", Tab, true)],
        "time_scale_of" => &[("id", Ent, false)],
        "time_scales" => &[],
        "biome" => &[("x", Num, false), ("z", Num, false)],
        "places" => &[("x", Num, false), ("z", Num, false), ("opts", Tab, true)],
        "place" => &[("id", Str, false)],
        "roads" => &[("x", Num, false), ("z", Num, false), ("within", Num, true)],
        "hide" => &[("id", Ent, false), ("seconds", Num, true), ("opts", Tab, true)],
        "show" | "hidden" | "attached" => &[("id", Ent, false)],
        "loop" => &[("slot", Str, false), ("name", Str, true), ("opts", Tab, true)],
        "loop_to" => &[
            ("player", Ent, false),
            ("slot", Str, false),
            ("name", Str, true),
            ("opts", Tab, true),
        ],
        "end_loop" => &[("slot", Str, false), ("player", Ent, true)],
        "loops" => &[("player", Ent, true)],
        "attach" => &[("id", Ent, false), ("part", Str, false), ("model", Str, false), ("how", Tab, true)],
        "detach" => &[("id", Ent, false), ("part", Str, true)],
        "movement_effect" => &[
            ("id", Ent, false),
            ("name", Str, false),
            ("settings", Tab, false),
            ("seconds", Num, true),
        ],
        "end_movement_effect" => &[("id", Ent, false), ("name", Str, true)],
        "busy" => &[("text", Str, false), ("done", Num, true)],
        "not_busy" => &[("text", Str, true)],
        "job" => &[
            ("text", Str, false),
            ("count", Num, false),
            ("step", Fun, false),
            ("done", Fun, true),
        ],
        _ => return None,
    })
}

fn want_text(w: Want) -> &'static str {
    match w {
        Want::Num => "a number",
        Want::Str => "a string",
        Want::Fun => "a function",
        Want::Tab => "a table",
        Want::Pos => "a position like {x = 0, y = 1, z = 0}",
        Want::Ent => "an entity id (a number)",
        Want::Any => "a value",
    }
}

/// What a literal argument is, when it is one.
#[derive(Debug, PartialEq)]
enum Lit {
    Num,
    Str(String),
    Nil,
    Bool,
    Tab,
    Fun,
    Unknown,
}

impl Lit {
    fn describe(&self) -> String {
        match self {
            Lit::Num => "a number".into(),
            Lit::Str(s) => format!("the string \"{s}\""),
            Lit::Nil => "nil".into(),
            Lit::Bool => "a boolean".into(),
            Lit::Tab => "a table".into(),
            Lit::Fun => "a function".into(),
            Lit::Unknown => "something else".into(),
        }
    }
}

/// Index of the token closing the bracket or block opened at `i`.
fn matching(toks: &[Token], i: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, t) in toks.iter().enumerate().skip(i) {
        let opens = (t.kind == Kind::Op && matches!(t.text.as_str(), "(" | "[" | "{")) || opens_block(toks, k);
        let closes = (t.kind == Kind::Op && matches!(t.text.as_str(), ")" | "]" | "}")) || closes_block(t);
        if opens {
            depth += 1;
        } else if closes {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
            if depth < 0 {
                return None;
            }
        }
    }
    None
}

/// The arguments of the call whose `(`, `{` or string is at `i`, as token
/// ranges, and the index of its last token.
fn call_args(toks: &[Token], i: usize) -> Option<(Vec<std::ops::Range<usize>>, usize)> {
    let t = toks.get(i)?;
    match t.kind {
        Kind::Str => return Some((std::iter::once(i..i + 1).collect(), i)),
        Kind::Op if t.text == "{" => {
            let end = matching(toks, i)?;
            return Some((std::iter::once(i..end + 1).collect(), end));
        }
        Kind::Op if t.text == "(" => {}
        _ => return None,
    }
    let end = matching(toks, i)?;
    let mut args = Vec::new();
    let mut start = i + 1;
    let mut k = i + 1;
    while k < end {
        let tk = &toks[k];
        let opens = (tk.kind == Kind::Op && matches!(tk.text.as_str(), "(" | "[" | "{")) || opens_block(toks, k);
        if opens {
            k = matching(toks, k)? + 1;
            continue;
        }
        if tk.is(",") {
            args.push(start..k);
            start = k + 1;
        }
        k += 1;
    }
    if start < end || !args.is_empty() {
        args.push(start..end);
    }
    Some((args, end))
}

fn literal(toks: &[Token], r: &std::ops::Range<usize>) -> Lit {
    let ts = &toks[r.clone()];
    match ts {
        [t] => match t.kind {
            Kind::Str => Lit::Str(t.value.clone()),
            Kind::Num => Lit::Num,
            Kind::Keyword if t.text == "nil" => Lit::Nil,
            Kind::Keyword if t.text == "true" || t.text == "false" => Lit::Bool,
            _ => Lit::Unknown,
        },
        [m, t] if m.is("-") && t.kind == Kind::Num => Lit::Num,
        [first, ..] if first.is("{") && matching(toks, r.start) == Some(r.end - 1) => Lit::Tab,
        [first, ..] if first.is("function") && matching(toks, r.start) == Some(r.end - 1) => Lit::Fun,
        _ => Lit::Unknown,
    }
}

/// Is `lit` wrong for `want`? (Luau turns numeric strings into numbers and
/// numbers into strings, so those pass.)
fn mismatch(want: Want, optional: bool, lit: &Lit) -> bool {
    match lit {
        Lit::Unknown => false,
        Lit::Nil => !optional && want != Want::Any,
        lit => match want {
            Want::Any => false,
            Want::Num | Want::Ent => match lit {
                Lit::Num => false,
                Lit::Str(s) => s.trim().parse::<f64>().is_err(),
                _ => true,
            },
            Want::Str => !matches!(lit, Lit::Str(_) | Lit::Num),
            Want::Fun => *lit != Lit::Fun,
            Want::Tab | Want::Pos => *lit != Lit::Tab,
        },
    }
}

/// `game.f(...)`, `game:f(...)` and `game.f` uses: unknown functions,
/// argument counts and literal types, events, names of things.
fn check_game_uses(cx: &mut Cx) {
    let toks = cx.toks;
    for i in 0..toks.len() {
        let t = &toks[i];
        if !(t.kind == Kind::Name && t.text == "game") {
            continue;
        }
        if i > 0 && (toks[i - 1].is(".") || toks[i - 1].is(":")) {
            continue;
        }
        let (Some(dot), Some(name)) = (toks.get(i + 1), toks.get(i + 2)) else {
            continue;
        };
        if !(dot.is(".") || dot.is(":")) || name.kind != Kind::Name {
            continue;
        }
        let f = name.text.clone();
        let known = GAME_FUNCTIONS.contains(&f.as_str());
        if !known {
            // Assigning a field (`game.x = 1`) fails too: the table is frozen.
            let msg = format!("game.{f} does not exist{}", did_you_mean(&function_suggestions(&f)));
            cx.push(
                name,
                f.chars().count(),
                "error",
                "unknown-function",
                msg,
                Some("the game functions are listed in the scripting reference (script_reference)".into()),
            );
            continue;
        }
        if dot.is(":") {
            cx.push(
                dot,
                1,
                "error",
                "colon-call",
                format!("game:{f}(...) passes `game` as the first argument; write game.{f}(...)"),
                None,
            );
            continue;
        }
        let Some((args, _)) = call_args(toks, i + 3) else {
            continue;
        };
        check_call(cx, &f, name, &args);
    }
}

fn check_call(cx: &mut Cx, f: &str, at: &Token, args: &[std::ops::Range<usize>]) {
    let toks = cx.toks;
    let Some(params) = signature(f) else {
        return;
    };
    let names: Vec<&str> = params.iter().map(|p| p.0).collect();
    let sig = format!("game.{f}({})", names.join(", "));
    // The last argument may expand to several values (a call or `...`).
    let expands = args
        .last()
        .and_then(|r| toks.get(r.end.wrapping_sub(1)))
        .is_some_and(|t| t.is(")") || t.is("..."));
    let required = params.iter().rposition(|p| !p.2).map(|k| k + 1).unwrap_or(0);
    let w = f.chars().count();
    if args.len() < required && !expands {
        cx.push(
            at,
            w,
            "error",
            "arg-count",
            format!(
                "game.{f} needs {required} argument{} ({sig}) but gets {}",
                if required == 1 { "" } else { "s" },
                args.len()
            ),
            None,
        );
    } else if args.len() > params.len() {
        cx.push(
            at,
            w,
            "warning",
            "arg-count",
            format!(
                "game.{f} takes at most {} argument{} ({sig}) but gets {}; the extra ones are ignored",
                params.len(),
                if params.len() == 1 { "" } else { "s" },
                args.len()
            ),
            None,
        );
    }
    for (k, (r, p)) in args.iter().zip(params).enumerate() {
        let lit = literal(toks, r);
        let Some(first) = toks.get(r.start) else {
            continue;
        };
        if mismatch(p.1, p.2, &lit) {
            let hint = match (&lit, p.1) {
                (Lit::Str(s), Want::Ent) => Some(format!(
                    "ids are numbers: get one with game.find(\"{s}\"), game.players() or the arguments of the event"
                )),
                (_, Want::Pos) => Some("positions are tables: {x = 1, y = 2, z = 3} or {1, 2, 3}".into()),
                (_, Want::Fun) => Some("pass a function: game.on(\"tick\", function(dt) ... end)".into()),
                _ => None,
            };
            cx.push(
                first,
                first.width(),
                "error",
                "arg-type",
                format!(
                    "game.{f}: argument {} ({}) should be {}, but it is {}",
                    k + 1,
                    p.0,
                    want_text(p.1),
                    lit.describe()
                ),
                hint,
            );
            continue;
        }
        if let Lit::Str(v) = &lit {
            check_name_arg(cx, f, p.0, v, first);
        }
    }
    if f == "spawn"
        && let Some(r) = args.first()
        && literal(toks, r) == Lit::Tab
    {
        check_spawn_table(cx, r.clone(), at);
    }
}

/// A literal name passed to a `game.*` function: is there such a thing?
fn check_name_arg(cx: &mut Cx, f: &str, param: &str, v: &str, at: &Token) {
    let known = cx.known;
    let (list, what, code, severity): (Option<Vec<String>>, &str, &str, &str) = match (f, param) {
        ("on", "event") => (
            Some(EVENTS.iter().map(|s| s.to_string()).collect()),
            "event",
            "unknown-event",
            "error",
        ),
        ("cutscene", "name") => (known.cutscenes.clone(), "cutscene", "unknown-cutscene", "warning"),
        ("effect", "name") => (known.effects.clone(), "effect", "unknown-effect", "warning"),
        ("flare", "name") => (known.flares.clone(), "flare effect", "unknown-flare", "warning"),
        ("flare_set", "name") => (known.flare_sets.clone(), "set of flares", "unknown-flare-set", "warning"),
        ("sound" | "sound_to", "name") => (known.sounds.clone(), "sound", "unknown-sound", "warning"),
        ("rig", "name") => (known.rigs.clone(), "rig", "unknown-rig", "warning"),
        ("find", "name") => (entity_names(cx, None), "entity", "unknown-entity", "warning"),
        _ => return,
    };
    let Some(list) = list else {
        return;
    };
    if list.iter().any(|n| n == v) {
        return;
    }
    let w = at.width();
    if code == "unknown-event" {
        let msg = format!("unknown event '{v}'{}", did_you_mean(&event_suggestions(v)));
        let hint = match v {
            "start" | "init" | "load" | "ready" | "begin" => {
                "code at the top of a script runs once when the game starts; behaviours get init(self)".to_string()
            }
            _ => format!("events are {}", EVENTS.join(", ")),
        };
        cx.push(at, w, severity, code, msg, Some(hint));
        return;
    }
    let sugg: Vec<String> = suggest(v, list.iter().map(String::as_str))
        .into_iter()
        .map(|s| format!("'{s}'"))
        .collect();
    let place = if what == "entity" { cx.world() } else { String::new() };
    let msg = format!("there is no {what} '{v}'{place}{}", did_you_mean(&sugg));
    let hint = match what {
        "entity" => format!(
            "named entities: {}; name one with entity_place/entity_update or spawn it with game.spawn{{name = \"{v}\", ...}}",
            short_list(&list)
        ),
        "cutscene" => format!("cutscenes: {}; make one with cutscene_save", short_list(&list)),
        "effect" => format!("effects: {}; make one with effect_save", short_list(&list)),
        "flare effect" | "set of flares" => format!("there are: {}; make one with flare_write", short_list(&list)),
        "sound" => format!("sounds: {}; project sounds are assets/sounds/<name>.wav", short_list(&list)),
        "rig" => format!("rigs: {}; make one with rig_save", short_list(&list)),
        _ => short_list(&list),
    };
    cx.push(at, w, severity, code, msg, Some(hint));
}

/// Entity names in the world (of `kind`, if given) and those scripts spawn.
fn entity_names(cx: &Cx, kind: Option<&str>) -> Option<Vec<String>> {
    let placed = cx.known.entities.as_ref()?;
    let mut v: Vec<String> = placed
        .iter()
        .chain(cx.spawned)
        .filter(|(n, k)| !n.is_empty() && kind.is_none_or(|want| k == want))
        .map(|(n, _)| n.clone())
        .collect();
    v.sort();
    v.dedup();
    Some(v)
}

/// `Name = "literal"` fields at the top level of the table at `r`.
fn table_fields(toks: &[Token], r: std::ops::Range<usize>) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut k = r.start + 1;
    while k + 1 < r.end {
        let t = &toks[k];
        let opens = (t.kind == Kind::Op && matches!(t.text.as_str(), "(" | "[" | "{")) || opens_block(toks, k);
        if opens {
            match matching(toks, k) {
                Some(e) => k = e + 1,
                None => break,
            }
            continue;
        }
        if t.kind == Kind::Name && toks[k + 1].is("=") && (toks[k - 1].is("{") || toks[k - 1].is(",") || toks[k - 1].is(";")) {
            out.push((k, t.text.clone()));
        }
        k += 1;
    }
    out
}

fn field_str<'t>(toks: &'t [Token], fields: &[(usize, String)], name: &str) -> Option<&'t Token> {
    let (k, _) = fields.iter().find(|f| f.1 == name)?;
    let v = toks.get(k + 2)?;
    let after = toks.get(k + 3);
    (v.kind == Kind::Str && after.is_none_or(|a| a.is(",") || a.is(";") || a.is("}"))).then_some(v)
}

fn check_spawn_table(cx: &mut Cx, r: std::ops::Range<usize>, at: &Token) {
    let toks = cx.toks;
    let fields = table_fields(toks, r.clone());
    let has = |n: &str| fields.iter().any(|f| f.1 == n);
    // Only judge missing fields when every entry is `name = value`.
    let mut entries = 0;
    let mut k = r.start + 1;
    let mut depth_ok = true;
    while k + 1 < r.end {
        let t = &toks[k];
        let opens = (t.kind == Kind::Op && matches!(t.text.as_str(), "(" | "[" | "{")) || opens_block(toks, k);
        if opens {
            match matching(toks, k) {
                Some(e) => k = e + 1,
                None => {
                    depth_ok = false;
                    break;
                }
            }
            continue;
        }
        if t.is(",") || t.is(";") {
            entries += 1;
        }
        k += 1;
    }
    let trailing = toks.get(r.end.wrapping_sub(2)).is_some_and(|t| t.is(",") || t.is(";"));
    let entries = if r.end - r.start > 2 { entries + usize::from(!trailing) } else { 0 };
    if depth_ok && entries == fields.len() {
        let missing: Vec<&str> = ["kind", "pos"].into_iter().filter(|n| !has(n)).collect();
        if !missing.is_empty() {
            cx.push(
                at,
                5,
                "error",
                "missing-field",
                format!("game.spawn needs {} in its table", missing.join(" and ")),
                Some("game.spawn{kind = \"coin\", pos = {x = 0, y = 1, z = 0}}".into()),
            );
        }
    }
    if let Some(v) = field_str(toks, &fields, "kind")
        && v.value == "player"
    {
        cx.push(
            v,
            v.width(),
            "error",
            "arg-type",
            "game.spawn cannot make players (kind \"player\")".into(),
            Some("players join by themselves; use another kind (\"npc\") with rig = \"player\" for a character".into()),
        );
    }
    let known = cx.known;
    let checks: [(&str, &Option<Vec<String>>, &str, &str); 3] = [
        ("rig", &known.rigs, "rig", "unknown-rig"),
        ("model", &known.prefabs, "prefab", "unknown-prefab"),
        ("script", &known.scripts, "script", "unknown-script"),
    ];
    for (field, list, what, code) in checks {
        let (Some(v), Some(list)) = (field_str(toks, &fields, field), list) else {
            continue;
        };
        if list.contains(&v.value) {
            continue;
        }
        // Built-in kit behaviours (`script = "kit/enemy"`) are scripts too.
        if field == "script" && v.value.starts_with(crate::kit::PREFIX) && crate::kit::source(&v.value).is_some() {
            continue;
        }
        let sugg: Vec<String> = suggest(&v.value, list.iter().map(String::as_str))
            .into_iter()
            .map(|s| format!("'{s}'"))
            .collect();
        cx.push(
            v,
            v.width(),
            "warning",
            code,
            format!("game.spawn: there is no {what} '{}'{}", v.value, did_you_mean(&sugg)),
            Some(format!("{what}s: {}", short_list(list))),
        );
    }
}

/// (name, kind) of entities scripts spawn with a literal `name`.
fn spawned_names(toks: &[Token], out: &mut Vec<(String, String)>) {
    for i in 0..toks.len() {
        if !(toks[i].kind == Kind::Name && toks[i].text == "game")
            || !toks.get(i + 1).is_some_and(|t| t.is("."))
            || !toks.get(i + 2).is_some_and(|t| t.text == "spawn")
        {
            continue;
        }
        let mut k = i + 3;
        if toks.get(k).is_some_and(|t| t.is("(")) {
            k += 1;
        }
        if !toks.get(k).is_some_and(|t| t.is("{")) {
            continue;
        }
        let Some(end) = matching(toks, k) else {
            continue;
        };
        let fields = table_fields(toks, k..end + 1);
        if let Some(n) = field_str(toks, &fields, "name") {
            let kind = field_str(toks, &fields, "kind").map(|t| t.value.clone()).unwrap_or_default();
            out.push((n.value.clone(), kind));
        }
    }
}

/// `require("name")` of a script that does not exist.
fn check_require(cx: &mut Cx) {
    let Some(scripts) = cx.known.scripts.clone() else {
        return;
    };
    let toks = cx.toks;
    for i in 0..toks.len() {
        if !(toks[i].kind == Kind::Name && toks[i].text == "require") || (i > 0 && (toks[i - 1].is(".") || toks[i - 1].is(":"))) {
            continue;
        }
        let k = if toks.get(i + 1).is_some_and(|t| t.is("(")) { i + 2 } else { i + 1 };
        let Some(v) = toks.get(k).filter(|t| t.kind == Kind::Str) else {
            continue;
        };
        let built_in = v.value.starts_with(crate::kit::PREFIX) && crate::kit::source(&v.value).is_some();
        if built_in || scripts.contains(&v.value) {
            continue;
        }
        let kit = crate::kit::names();
        let sugg: Vec<String> = suggest(&v.value, scripts.iter().map(String::as_str).chain(kit.iter().map(String::as_str)))
            .into_iter()
            .map(|s| format!("'{s}'"))
            .collect();
        cx.push(
            v,
            v.width(),
            "error",
            "unknown-script",
            format!(
                "require: there is no script '{}' (scripts/{}.luau){}",
                v.value,
                v.value,
                did_you_mean(&sugg)
            ),
            Some(format!("scripts: {}", short_list(&scripts))),
        );
    }
}

/// Comparisons of trigger names (the 3rd argument of `enter`/`exit`
/// handlers) and `self.name` with names nothing has.
fn check_trigger_names(cx: &mut Cx) {
    let toks = cx.toks;
    let mut params: HashSet<String> = HashSet::new();
    for i in 0..toks.len() {
        // game.on("enter", function(a, b, name)
        if toks[i].text == "game"
            && toks.get(i + 1).is_some_and(|t| t.is("."))
            && toks.get(i + 2).is_some_and(|t| t.text == "on")
            && toks.get(i + 3).is_some_and(|t| t.is("("))
            && toks
                .get(i + 4)
                .is_some_and(|t| t.kind == Kind::Str && (t.value == "enter" || t.value == "exit"))
            && toks.get(i + 5).is_some_and(|t| t.is(","))
            && toks.get(i + 6).is_some_and(|t| t.is("function"))
            && toks.get(i + 7).is_some_and(|t| t.is("("))
        {
            let mut names = Vec::new();
            for k in i + 8..toks.len() {
                let t = &toks[k];
                if t.is(")") {
                    break;
                }
                // Names right after `(` or `,` (not type annotations).
                if t.kind == Kind::Name && (toks[k - 1].is("(") || toks[k - 1].is(",")) {
                    names.push(t.text.clone());
                }
            }
            if let Some(n) = names.get(2) {
                params.insert(n.clone());
            }
        }
    }
    let triggers = entity_names(cx, Some("trigger"));
    let all = entity_names(cx, None);
    for i in 0..toks.len() {
        let t = &toks[i];
        if !(t.is("==") || t.is("~=")) || i == 0 {
            continue;
        }
        let (Some(l), Some(r)) = (toks.get(i - 1), toks.get(i + 1)) else {
            continue;
        };
        let (side, lit, side_at) = if r.kind == Kind::Str {
            (l, r, i - 1)
        } else if l.kind == Kind::Str {
            (r, l, i + 1)
        } else {
            continue;
        };
        if side.kind != Kind::Name {
            continue;
        }
        let dotted = side_at > 0 && toks[side_at - 1].is(".");
        let (list, what) = if !dotted && params.contains(&side.text) && (side_at == 0 || !toks[side_at - 1].is(":")) {
            (&triggers, "trigger")
        } else if dotted && side.text == "name" && side_at >= 2 && toks[side_at - 2].text == "self" {
            (&all, "entity")
        } else {
            continue;
        };
        let Some(list) = list else {
            continue;
        };
        if list.contains(&lit.value) {
            continue;
        }
        let sugg: Vec<String> = suggest(&lit.value, list.iter().map(String::as_str))
            .into_iter()
            .map(|s| format!("'{s}'"))
            .collect();
        let msg = format!("there is no {what} named '{}'{}{}", lit.value, cx.world(), did_you_mean(&sugg));
        let hint = format!("{what}s with names: {}; this comparison is never true", short_list(list));
        let code = if what == "trigger" { "unknown-trigger" } else { "unknown-entity" };
        cx.push(lit, lit.width(), "warning", code, msg, Some(hint));
    }
}

/// Luau's globals: assigning these is never a typo for a local.
const BUILTINS: &[&str] = &[
    "game",
    "math",
    "string",
    "table",
    "print",
    "require",
    "coroutine",
    "bit32",
    "utf8",
    "buffer",
    "vector",
    "debug",
    "_G",
];

const ASSIGN_OPS: &[&str] = &["=", "+=", "-=", "*=", "/=", "%=", "^=", "..=", "//="];

struct Frame {
    locals: Vec<String>,
    is_fn: bool,
    /// Open brackets when the block started.
    base: usize,
}

/// Assignments to names never declared, inside functions: probably a
/// forgotten `local`.
fn check_globals(cx: &mut Cx) {
    let toks = cx.toks;
    let mut frames = vec![Frame {
        locals: Vec::new(),
        is_fn: false,
        base: 0,
    }];
    let mut brackets = 0usize;
    let mut pending: Vec<String> = Vec::new();
    // (token index, name, inside a function, declared)
    let mut sets: Vec<(usize, String, bool, bool)> = Vec::new();
    // Top-level locals and where they are declared (token index).
    let mut top_locals: HashMap<String, usize> = HashMap::new();
    let declared = |frames: &[Frame], n: &str| frames.iter().any(|f| f.locals.iter().any(|l| l == n));
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        match (t.kind, t.text.as_str()) {
            (Kind::Op, "(" | "[" | "{") => brackets += 1,
            (Kind::Op, ")" | "]" | "}") => brackets = brackets.saturating_sub(1),
            (Kind::Keyword, "local") => {
                if toks.get(i + 1).is_some_and(|t| t.is("function")) {
                    if let Some(n) = toks.get(i + 2).filter(|t| t.kind == Kind::Name) {
                        frames.last_mut().unwrap().locals.push(n.text.clone());
                    }
                    i += 1;
                    continue;
                }
                let mut j = i + 1;
                while let Some(n) = toks.get(j).filter(|t| t.kind == Kind::Name) {
                    if frames.len() == 1 {
                        top_locals.entry(n.text.clone()).or_insert(j);
                    }
                    frames.last_mut().unwrap().locals.push(n.text.clone());
                    j += 1;
                    // `local x: number`: skip the type.
                    if toks.get(j).is_some_and(|t| t.is(":")) {
                        while toks.get(j).is_some_and(|t| !t.is(",") && !t.is("=") && t.line == n.line) {
                            j += 1;
                        }
                    }
                    if toks.get(j).is_some_and(|t| t.is(",")) {
                        j += 1;
                    } else {
                        break;
                    }
                }
                i = j;
                continue;
            }
            (Kind::Keyword, "function") => {
                let local = i > 0 && toks[i - 1].is("local");
                let mut j = i + 1;
                let mut path = Vec::new();
                let mut method = false;
                while let Some(n) = toks.get(j).filter(|t| t.kind == Kind::Name) {
                    path.push(j);
                    j += 1;
                    if toks.get(j).is_some_and(|t| t.is(".")) {
                        j += 1;
                    } else if toks.get(j).is_some_and(|t| t.is(":")) {
                        method = true;
                        j += 1;
                    } else {
                        let _ = n;
                        break;
                    }
                }
                if path.len() == 1 && !local {
                    let n = &toks[path[0]].text;
                    sets.push((path[0], n.clone(), frames.iter().any(|f| f.is_fn), declared(&frames, n)));
                }
                let mut params = Vec::new();
                if method {
                    params.push("self".to_string());
                }
                if toks.get(j).is_some_and(|t| t.is("(")) {
                    let close = matching(toks, j).unwrap_or(toks.len().saturating_sub(1));
                    let mut depth = 0;
                    for k in j..close {
                        let tk = &toks[k];
                        if tk.is("(") || tk.is("{") || tk.is("[") {
                            depth += 1;
                        } else if tk.is(")") || tk.is("}") || tk.is("]") {
                            depth -= 1;
                        } else if depth == 1 && tk.kind == Kind::Name && (toks[k - 1].is("(") || toks[k - 1].is(",")) {
                            params.push(tk.text.clone());
                        }
                    }
                    j = close + 1;
                }
                frames.push(Frame {
                    locals: params,
                    is_fn: true,
                    base: brackets,
                });
                i = j;
                continue;
            }
            (Kind::Keyword, "for") => {
                let mut j = i + 1;
                while let Some(tk) = toks.get(j) {
                    if tk.is("=") || tk.is("in") || tk.is("do") {
                        break;
                    }
                    if tk.kind == Kind::Name && (toks[j - 1].is("for") || toks[j - 1].is(",")) {
                        pending.push(tk.text.clone());
                    }
                    j += 1;
                }
                i = j;
                continue;
            }
            (Kind::Keyword, "do" | "repeat") | (Kind::Keyword, "if") if opens_block(toks, i) => {
                frames.push(Frame {
                    locals: std::mem::take(&mut pending),
                    is_fn: false,
                    base: brackets,
                });
            }
            (Kind::Keyword, "end" | "until") => {
                if frames.len() > 1 {
                    let f = frames.pop().unwrap();
                    brackets = f.base;
                }
            }
            (Kind::Name, n) => {
                let next = toks.get(i + 1);
                let prev = i.checked_sub(1).map(|p| &toks[p]);
                let assigns = next.is_some_and(|t| t.kind == Kind::Op && ASSIGN_OPS.contains(&t.text.as_str()));
                let member = prev.is_some_and(|p| p.is(".") || p.is(":") || p.is("::") || p.text == "type" || p.text == "export");
                let top = frames.last().unwrap();
                if assigns && !member && brackets == top.base {
                    sets.push((i, n.to_string(), frames.iter().any(|f| f.is_fn), declared(&frames, n)));
                }
            }
            _ => {}
        }
        i += 1;
    }
    let top_level: HashSet<&str> = sets.iter().filter(|s| !s.2 && !s.3).map(|s| s.1.as_str()).collect();
    let mut seen: HashMap<String, ()> = HashMap::new();
    for (k, name, in_fn, decl) in &sets {
        if !in_fn || *decl || top_level.contains(name.as_str()) || BUILTINS.contains(&name.as_str()) || name == "_" {
            continue;
        }
        if seen.insert(name.clone(), ()).is_some() {
            continue;
        }
        let at = &toks[*k];
        let is_fn = toks.get(k.wrapping_sub(1)).is_some_and(|t| t.is("function"));
        let (msg, hint) = if is_fn {
            (
                format!("`function {name}` inside a function makes a global of this script; did you mean `local function {name}`?"),
                format!("write `local function {name}(...)`, or define it at the top level of the script"),
            )
        } else if let Some(&d) = top_locals.get(name.as_str()).filter(|&&d| d > *k) {
            // Declared, but further down: Luau's `local` only counts from
            // its line on, so this function sets a global of that name.
            (
                format!(
                    "`{name}` is declared with `local` further down (line {}), after this function, so here it is still a global of this script, not that local",
                    toks[d].line
                ),
                format!(
                    "move `local {name} = ...` (line {}) above this function; a `local` only counts from its own line down",
                    toks[d].line
                ),
            )
        } else {
            (
                format!(
                    "`{name}` is assigned inside a function but never declared, so it becomes a global of this script; did you mean `local {name}`?"
                ),
                format!(
                    "write `local {name} = ...` if it is only used here, or declare `local {name}` at the top of the script (above this function) to share it between calls"
                ),
            )
        };
        cx.push(at, name.chars().count(), "warning", "global-in-function", msg, Some(hint));
    }
}

#[cfg(test)]
mod tests;
