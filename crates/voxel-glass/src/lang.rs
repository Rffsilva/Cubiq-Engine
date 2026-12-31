//! Reading the language: a screen or a look from its text.

use std::collections::BTreeMap;

use crate::style::{self, Colours, Style};

/// The reference, for agents.
pub const LANGUAGE: &str = include_str!("LANGUAGE.md");

pub const MAX_NODES: usize = 1500;
/// Most copies one `each` makes.
pub const MAX_EACH: usize = 200;

/// What a kind does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// Holds others.
    Box,
    Text,
    Bar,
    Ring,
    Button,
    Toggle,
    Slider,
    Choice,
    Input,
    Slot,
    Icon,
    Picture,
    Key,
    Rule,
    Space,
}

pub struct Kind {
    pub name: &'static str,
    pub what: What,
    /// Its look starts from this kind's.
    pub from: &'static str,
}

impl std::fmt::Debug for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name)
    }
}

pub const KINDS: &[Kind] = &[
    kind("col", What::Box, ""),
    kind("row", What::Box, ""),
    kind("grid", What::Box, ""),
    kind("stack", What::Box, ""),
    kind("panel", What::Box, ""),
    kind("card", What::Box, "panel"),
    kind("plate", What::Box, ""),
    kind("veil", What::Box, ""),
    kind("shape", What::Box, ""),
    kind("text", What::Text, ""),
    kind("title", What::Text, "text"),
    kind("heading", What::Text, "text"),
    kind("label", What::Text, "text"),
    kind("number", What::Text, "text"),
    kind("small", What::Text, "text"),
    kind("quote", What::Text, "text"),
    kind("bar", What::Bar, ""),
    kind("ring", What::Ring, ""),
    kind("button", What::Button, ""),
    kind("tab", What::Button, "button"),
    kind("toggle", What::Toggle, "button"),
    kind("slider", What::Slider, "button"),
    kind("choice", What::Choice, "button"),
    kind("input", What::Input, ""),
    kind("slot", What::Slot, ""),
    kind("icon", What::Icon, ""),
    kind("picture", What::Picture, ""),
    kind("canvas", What::Picture, "picture"),
    kind("key", What::Key, ""),
    kind("rule", What::Rule, ""),
    kind("space", What::Space, ""),
];

const fn kind(name: &'static str, what: What, from: &'static str) -> Kind {
    Kind { name, what, from }
}

pub fn find_kind(name: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.name == name)
}

/// The states a thing can be in; later ones lie over earlier ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Plain,
    On,
    Focus,
    Press,
    Off,
}

const STATES: &[(&str, State)] = &[
    ("on", State::On),
    ("focus", State::Focus),
    ("press", State::Press),
    ("off", State::Off),
];

/// One `style` line.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    /// A kind, a class starting with '.', or both: `button.big`.
    pub on: String,
    pub state: State,
    pub style: Style,
}

/// Colours and styles that belong together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub name: String,
    pub about: String,
    pub colours: Colours,
    pub rules: Vec<Rule>,
    /// Room kept free at the edges of the screen, units.
    pub margin: f32,
}

/// Something is wrong with the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub line: usize,
    pub message: String,
    pub hint: String,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)?;
        if !self.hint.is_empty() {
            write!(f, " ({})", self.hint)?;
        }
        Ok(())
    }
}

impl std::error::Error for Fault {}

/// One thing of a screen, with what it holds.
#[derive(Clone, Debug)]
pub struct Node {
    pub line: usize,
    pub kind: &'static Kind,
    pub id: String,
    /// The id was written, not made up.
    pub named: bool,
    pub text: String,
    pub classes: Vec<String>,
    pub style: Style,
    pub set: BTreeMap<&'static str, String>,
    /// Widths and heights that come from values: `w={life}`.
    pub sizes: Vec<(&'static str, String)>,
    /// Another thing has the same id; only one of them shows at a time.
    pub twin: bool,
    pub kids: Vec<Node>,
}

/// Settings that may hold a value: `w={life}`, `h={it.tall}%`.
const SIZES: &[&str] = &["w", "h", "min_w", "max_w", "min_h"];

impl Node {
    pub fn get(&self, k: &str) -> Option<&str> {
        self.set.get(k).map(|s| s.as_str())
    }
    pub fn has(&self, k: &str) -> bool {
        self.set.contains_key(k)
    }
    pub fn num(&self, k: &str) -> Option<f32> {
        self.get(k)?.parse().ok()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    /// Over the game; the player keeps playing.
    Hud,
    /// Takes the pointer and the keys.
    Menu,
}

#[derive(Clone, Debug)]
pub struct Page {
    pub name: String,
    pub nodes: Vec<Node>,
}

/// A screen read from its text.
#[derive(Clone, Debug)]
pub struct Glass {
    pub name: String,
    pub about: String,
    pub sort: Sort,
    pub look: Look,
    /// Shown whatever page is open.
    pub nodes: Vec<Node>,
    pub pages: Vec<Page>,
    /// Example values.
    pub preview: BTreeMap<String, serde_json::Value>,
    /// What tabs start on when the game does not say: the first of each row.
    pub starts: BTreeMap<String, String>,
}

/// Settings of a thing that are not style: name, what it takes.
pub const PROPS: &[(&str, &str)] = &[
    (
        "at",
        "where it is pinned: top_left, top, top_right, left, center, right, bottom_left, bottom, bottom_right",
    ),
    ("x", "units to the right of there"),
    ("y", "units down from there"),
    ("value", "the value it shows or changes"),
    ("max", "what the value is out of: a number or a value (100)"),
    ("min", "the least a slider goes to (0)"),
    ("step", "how much a slider moves at once"),
    ("options", "what a choice offers: options=Low|Medium|High"),
    ("if", "shown while this holds: if=gold>10"),
    ("each", "repeated for every entry of this list"),
    ("as", "the name an entry goes by inside (it)"),
    ("on", "picked out while this holds"),
    ("off", "cannot be used while this holds"),
    ("go", "the page a click opens, or back"),
    ("set", "a value a click sets on this screen: set=tab:stats"),
    ("cols", "columns of a grid"),
    ("enter", "how it comes in: enter=rise,0.3"),
    ("leave", "how it goes: leave=fade,0.2"),
    ("delay", "seconds before it comes in"),
    ("stagger", "seconds between its children coming in"),
    ("loop", "what it does all the time: loop=pulse,1.5"),
    ("react", "what it does when a value changes: react=health,shake"),
    ("icon", "an icon before its text"),
    ("key", "the key that also clicks it, shown on it"),
    ("hint", "text while an input is empty"),
    ("tip", "text beside the pointer: first line is the title"),
    ("start", "where a ring starts, degrees from the top"),
    ("sweep", "how far a ring goes round, degrees"),
    ("letters", "how many letters an input takes"),
    ("say", "its name in words, where it shows only a picture"),
    ("up", "id that has the focus after going up"),
    ("down", "id that has the focus after going down"),
    ("left", "id that has the focus after going left"),
    ("right", "id that has the focus after going right"),
    ("back", "the way from full a bar runs: back=yes fills from the right"),
];

const FLAGS: &[&str] = &["first", "count", "click", "follow", "show"];

pub const ENTERS: &[&str] = &[
    "fade", "rise", "fall", "left", "right", "grow", "pop", "drop", "wipe", "unfold", "type", "none",
];
pub const LOOPS: &[&str] = &["pulse", "blink", "bob", "spin", "shake", "sway"];
pub const REACTS: &[&str] = &["shake", "punch", "flash"];
pub const PLACES: &[&str] = &[
    "top_left",
    "top",
    "top_right",
    "left",
    "center",
    "right",
    "bottom_left",
    "bottom",
    "bottom_right",
];

/// ", did you mean 'x'?" for a name close to one of these.
pub fn near<'a>(name: &str, of: impl Iterator<Item = &'a str>) -> String {
    let best = of.map(|o| (apart(name, o), o)).min();
    match best {
        Some((d, o)) if d <= 1 + name.len() / 4 => format!(", did you mean '{o}'?"),
        _ => String::new(),
    }
}

fn apart(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, c) in a.chars().enumerate() {
        let mut old = row[0];
        row[0] = i + 1;
        for j in 0..b.len() {
            let up = row[j + 1];
            row[j + 1] = (old + (c != b[j]) as usize).min(up + 1).min(row[j] + 1);
            old = up;
        }
    }
    row[b.len()]
}

/// A word of a line.
#[derive(Clone, Debug, PartialEq)]
enum Token {
    Word(String),
    Text(String),
    Pair(String, String),
}

fn tokens(line: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let mut it = line.chars().peekable();
    let quoted = |it: &mut std::iter::Peekable<std::str::Chars>| {
        let mut s = String::new();
        loop {
            match it.next() {
                None => return Err("a \" is never closed".to_string()),
                Some('"') => return Ok(s),
                Some('\\') => match it.next() {
                    Some('n') => s.push('\n'),
                    Some(c) => s.push(c),
                    None => return Err("a \" is never closed".to_string()),
                },
                Some(c) => s.push(c),
            }
        }
    };
    while let Some(c) = it.peek().copied() {
        if c.is_whitespace() {
            it.next();
        } else if c == '"' {
            it.next();
            out.push(Token::Text(quoted(&mut it)?));
        } else {
            let mut w = String::new();
            let mut depth = 0i32;
            let mut pair = None;
            while let Some(c) = it.peek().copied() {
                if c.is_whitespace() && depth <= 0 {
                    break;
                }
                it.next();
                match c {
                    '[' | '{' => depth += 1,
                    ']' | '}' => depth -= 1,
                    '=' if pair.is_none() && depth <= 0 => {
                        pair = Some(std::mem::take(&mut w));
                        if it.peek() == Some(&'"') {
                            it.next();
                            w = quoted(&mut it)?;
                            break;
                        }
                        continue;
                    }
                    // Text inside a list or table keeps its quotes and spaces.
                    '"' if depth > 0 => {
                        w.push('"');
                        while let Some(c) = it.next() {
                            w.push(c);
                            if c == '\\' {
                                w.extend(it.next());
                            } else if c == '"' {
                                break;
                            }
                        }
                        continue;
                    }
                    _ => {}
                }
                w.push(c);
            }
            out.push(match pair {
                Some(k) => Token::Pair(k, w),
                None => Token::Word(w),
            });
        }
    }
    Ok(out)
}

fn fault(line: usize, m: impl Into<String>) -> Fault {
    let m = m.into();
    // What a message says after ", did you mean" is the hint.
    match m.split_once(", did you mean") {
        Some((a, b)) => Fault {
            line,
            message: a.into(),
            hint: format!("did you mean{b}"),
        },
        None => Fault {
            line,
            message: m,
            hint: String::new(),
        },
    }
}

/// Lines with their number, indent and words; comments (`//`) left out.
fn lines(text: &str) -> Result<Vec<(usize, usize, Vec<Token>)>, Fault> {
    let mut out = Vec::new();
    for (i, l) in text.lines().enumerate() {
        let mut quoted = false;
        let mut end = l.len();
        let b = l.as_bytes();
        for k in 0..b.len() {
            match b[k] {
                b'"' if k == 0 || b[k - 1] != b'\\' => quoted = !quoted,
                // A comment stands at the start or after a space (not in "a//b").
                b'/' if !quoted && b.get(k + 1) == Some(&b'/') && (k == 0 || b[k - 1] == b' ') => {
                    end = k;
                    break;
                }
                _ => {}
            }
        }
        let l = &l[..end];
        if l.trim().is_empty() {
            continue;
        }
        let indent = l
            .chars()
            .take_while(|c| c.is_whitespace())
            .map(|c| if c == '\t' { 4 } else { 1 })
            .sum();
        out.push((i + 1, indent, tokens(l.trim()).map_err(|m| fault(i + 1, m))?));
    }
    Ok(out)
}

/// Finds a look's text by name.
pub type Find<'a> = &'a dyn Fn(&str) -> Option<String>;

fn no_name(n: &str) -> bool {
    n.is_empty() || n.len() > 64 || !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// `style button.big:focus fill=...`
fn style_line(line: usize, t: &[Token], colours: &Colours) -> Result<Rule, Fault> {
    let Some(Token::Word(on)) = t.first() else {
        return Err(fault(line, "write: style KIND or style .CLASS, then name=value"));
    };
    let (on, state) = match on.split_once(':') {
        Some((o, s)) => (
            o,
            STATES
                .iter()
                .find(|x| x.0 == s)
                .ok_or_else(|| fault(line, format!("no state '{s}': on, focus, press or off")))?
                .1,
        ),
        None => (on.as_str(), State::Plain),
    };
    let kind = on.split('.').next().unwrap_or("");
    if !kind.is_empty() && find_kind(kind).is_none() {
        return Err(fault(line, format!("no kind '{kind}'{}", near(kind, KINDS.iter().map(|k| k.name)))));
    }
    let mut s = Style::default();
    for x in &t[1..] {
        let (k, v) = match x {
            Token::Pair(k, v) => (k.as_str(), v.as_str()),
            Token::Word(w) if w == "upper" => ("upper", "yes"),
            _ => return Err(fault(line, "a style holds only name=value")),
        };
        if !s.set(k, v, colours).map_err(|m| fault(line, m))? {
            return Err(fault(
                line,
                format!("no style setting '{k}'{}", near(k, style::KEYS.iter().copied())),
            ));
        }
    }
    Ok(Rule {
        on: on.into(),
        state,
        style: s,
    })
}

fn colour_line(line: usize, t: &[Token], colours: &mut Colours) -> Result<(), Fault> {
    if t.is_empty() {
        return Err(fault(line, "write: color NAME #rrggbb (or color NAME=#rrggbb NAME=...)"));
    }
    let mut put = |n: &str, v: &str| {
        if no_name(n) {
            return Err(fault(line, format!("'{n}' is not a name for a colour")));
        }
        match style::ink(v, colours).map_err(|m| fault(line, m))? {
            style::Ink::Plain(c) => {
                colours.insert(n.into(), c);
                Ok(())
            }
            style::Ink::Value(..) => Err(fault(
                line,
                "a named colour cannot come from a value; use {value} where the colour is used",
            )),
        }
    };
    let mut i = 0;
    while i < t.len() {
        match (&t[i], t.get(i + 1)) {
            (Token::Pair(n, v), _) => put(n, v)?,
            (Token::Word(n), Some(Token::Word(v))) => {
                put(n, v)?;
                i += 1;
            }
            _ => return Err(fault(line, "write: color NAME #rrggbb")),
        }
        i += 1;
    }
    Ok(())
}

/// Read a look by itself. It starts from the look it names (`look mine from
/// ember`) or from the plain one.
pub fn parse_look(text: &str, find: Find) -> Result<Look, Fault> {
    let ls = lines(text)?;
    let Some((n, _, head)) = ls.first() else {
        return Err(fault(1, "an empty look"));
    };
    let (Some(Token::Word(w)), Some(Token::Word(name))) = (head.first(), head.get(1)) else {
        return Err(fault(*n, "a look starts with: look NAME \"what it is like\""));
    };
    if w != "look" || no_name(name) {
        return Err(fault(*n, "a look starts with: look NAME \"what it is like\""));
    }
    // Its own faults, with their own lines, before those of what it is made from.
    let own = |f: &str| if f == name { Some(text.to_string()) } else { find(f) };
    look_with(name, &[], &own)
}

/// The texts of a look and all it starts from, the furthest first.
fn chain(name: &str, find: Find) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut next = Some(name.to_string());
    while let Some(n) = next {
        if out.len() > 5 {
            return Err("looks that start from each other in a circle".into());
        }
        let t = find(&n).ok_or_else(|| format!("no look '{n}'"))?;
        let head = lines(&t).map_err(|e| format!("look '{n}': {e}"))?;
        let w: Vec<&str> = head.first().map_or(vec![], |h| {
            h.2.iter()
                .filter_map(|t| if let Token::Word(w) = t { Some(w.as_str()) } else { None })
                .collect()
        });
        next = match w[..] {
            [_, _, "from", f, ..] => Some(f.into()),
            _ => (n != "plain").then(|| "plain".into()),
        };
        out.push(t);
    }
    out.reverse();
    Ok(out)
}

fn of_look(name: &str, e: Fault) -> Fault {
    Fault {
        message: format!("look '{name}': {}", e.message),
        ..e
    }
}

/// A look with other colours put in place of its own before its styles are
/// read, so that `accent` changes everywhere it is used.
pub fn look_with(name: &str, colours: &[(usize, Vec<(String, String)>)], find: Find) -> Result<Look, Fault> {
    let texts = chain(name, find).map_err(|m| fault(1, m))?;
    let mut all: Colours = Colours::new();
    let mut look = Look {
        margin: 48.0,
        ..Default::default()
    };
    let mut parsed = Vec::new();
    for t in &texts {
        let ls = lines(t)?;
        for (n, _, t) in &ls {
            if t[0] == Token::Word("color".into()) {
                colour_line(*n, &t[1..], &mut all).map_err(|e| of_look(name, e))?;
            }
        }
        parsed.push(ls);
    }
    for (n, cs) in colours {
        let t: Vec<Token> = cs.iter().map(|(a, b)| Token::Pair(a.clone(), b.clone())).collect();
        colour_line(*n, &t, &mut all)?;
    }
    look.colours = all;
    for ls in &parsed {
        for (n, _, t) in ls {
            match &t[0] {
                Token::Word(w) if w == "look" => {
                    look.about = t
                        .iter()
                        .find_map(|t| if let Token::Text(s) = t { Some(s.clone()) } else { None })
                        .unwrap_or_default();
                }
                Token::Word(w) if w == "color" => {}
                Token::Word(w) if w == "margin" => {
                    if let Some(Token::Word(v)) = t.get(1) {
                        look.margin = style::number(v, 0.0, 400.0).map_err(|m| fault(1, format!("look '{name}' line {n}: {m}")))?;
                    }
                }
                Token::Word(w) if w == "style" => {
                    let r = style_line(*n, &t[1..], &look.colours).map_err(|e| of_look(name, e))?;
                    look.rules.push(r);
                }
                _ => {
                    return Err(fault(
                        1,
                        format!(
                            "look '{name}' line {n}: a look holds color, style and margin lines, such as `style button.primary fill=accent`"
                        ),
                    ));
                }
            }
        }
    }
    look.name = name.into();
    Ok(look)
}

struct Reader {
    look: Look,
    count: usize,
    ids: Ids,
    /// The page being read.
    page: Option<String>,
}

type Ids = BTreeMap<String, Vec<Place>>;

/// Where an id is used.
struct Place {
    line: usize,
    page: Option<String>,
    /// The conditions it shows under, its own and those of what holds it.
    ifs: Vec<String>,
}

impl Place {
    /// Written so that the two are not on the screen together.
    fn never_with(&self, o: &Place) -> bool {
        let pages = matches!((&self.page, &o.page), (Some(a), Some(b)) if a != b);
        pages || !self.ifs.is_empty() && !o.ifs.is_empty() && self.ifs != o.ifs
    }
}

impl Reader {
    /// The thing on line `n`, inside the things `around` it.
    fn node(&mut self, n: usize, t: &[Token], around: &[&Node]) -> Result<Node, Fault> {
        let Token::Word(name) = &t[0] else {
            return Err(fault(n, "a line starts with a kind: text, button, bar, panel ..."));
        };
        let kind = find_kind(name).ok_or_else(|| fault(n, format!("no kind '{name}'{}", near(name, KINDS.iter().map(|k| k.name)))))?;
        self.count += 1;
        if self.count > MAX_NODES {
            return Err(fault(n, format!("at most {MAX_NODES} things on a screen")));
        }
        let mut node = Node {
            line: n,
            kind,
            id: String::new(),
            named: false,
            text: String::new(),
            classes: vec![],
            style: Style::default(),
            set: BTreeMap::new(),
            sizes: vec![],
            twin: false,
            kids: vec![],
        };
        let pictured = matches!(kind.what, What::Icon | What::Picture | What::Key);
        for x in &t[1..] {
            match x {
                Token::Text(s) => {
                    if !node.text.is_empty() {
                        return Err(fault(n, "two texts on one line"));
                    }
                    node.text = s.clone();
                }
                Token::Word(w) if w.starts_with('.') => {
                    let of = format!("{}{w}", kind.name);
                    let known = self.look.rules.iter().any(|r| r.on == *w || r.on == of);
                    if !known {
                        let names = self.look.rules.iter().map(|r| r.on.as_str()).filter(|o| o.starts_with('.'));
                        return Err(fault(n, format!("no style '{w}': add a line 'style {w} ...'{}", near(w, names))));
                    }
                    node.classes.push(w.clone());
                }
                Token::Word(w) if w == "upper" => node.style.upper = Some(true),
                Token::Word(w) if FLAGS.contains(&w.as_str()) => {
                    let f = FLAGS.iter().find(|f| *f == w).unwrap();
                    node.set.insert(f, "yes".into());
                }
                Token::Word(w) if pictured && node.text.is_empty() => node.text = w.clone(),
                Token::Word(w) if !node.named => {
                    if no_name(w) {
                        return Err(fault(n, format!("'{w}' is not an id: 1 to 64 letters, digits, '_' or '-'")));
                    }
                    node.id = w.clone();
                    node.named = true;
                }
                Token::Word(w) => {
                    return Err(fault(
                        n,
                        format!("'{w}' means nothing here: texts stand in \"quotes\", settings are name=value"),
                    ));
                }
                Token::Pair(k, v) if k == "id" => {
                    if no_name(v) {
                        return Err(fault(n, format!("'{v}' is not an id")));
                    }
                    node.id = v.clone();
                    node.named = true;
                }
                Token::Pair(k, v) => {
                    if let Some((p, how)) = PROPS.iter().find(|p| p.0 == k) {
                        check(p, v).map_err(|m| fault(n, format!("{m} ({k}: {how})")))?;
                        node.set.insert(p, v.clone());
                    } else if let Some(size) = SIZES.iter().find(|s| *s == k && v.contains('{')) {
                        if crate::data::names(v).is_empty() {
                            return Err(fault(n, format!("'{k}={v}': write {k}={{NAME}}, or {k}={{NAME}}%")));
                        }
                        node.sizes.push((size, v.clone()));
                    } else if !node.style.set(k, v, &self.look.colours).map_err(|m| fault(n, m))? {
                        let all = PROPS.iter().map(|p| p.0).chain(style::KEYS.iter().copied());
                        return Err(fault(n, format!("no setting '{k}'{}", near(k, all))));
                    }
                }
            }
        }
        if !node.named {
            node.id = format!("{}{}", kind.name, n);
        } else {
            // One id twice is fine when the two never show together: on
            // different pages, or each under an `if` of its own.
            let place = Place {
                line: n,
                page: self.page.clone(),
                ifs: around
                    .iter()
                    .copied()
                    .chain([&node])
                    .filter_map(|x| x.get("if"))
                    .map(str::to_string)
                    .collect(),
            };
            let same = self.ids.entry(node.id.clone()).or_default();
            if let Some(at) = same.iter().find(|p| !p.never_with(&place)) {
                return Err(fault(
                    n,
                    format!(
                        "the id '{}' is already used on line {}; two may share one when each has its own if= (or stands on its own page), so that only one shows",
                        node.id, at.line
                    ),
                ));
            }
            node.twin = !same.is_empty();
            same.push(place);
        }
        let need = |k: &str, how: &str| {
            if node.has(k) {
                Ok(())
            } else {
                Err(fault(n, format!("a {} needs {k}= ({how})", kind.name)))
            }
        };
        match kind.what {
            What::Bar | What::Ring => need("value", "the value that fills it, or a number")?,
            What::Slot => need("value", "the value that holds its item")?,
            What::Toggle | What::Slider | What::Choice => need("value", "the value it changes")?,
            What::Icon if node.text.is_empty() => return Err(fault(n, "write: icon NAME (icon sword)")),
            What::Icon if !node.text.contains('{') && crate::font::icon(&node.text).is_none() => {
                return Err(fault(
                    n,
                    format!("no icon '{}'{}", node.text, near(&node.text, crate::font::icon_names())),
                ));
            }
            What::Picture if node.text.is_empty() && kind.name == "canvas" => {
                return Err(fault(n, "write: canvas NAME (one a script paints with game.canvas and game.paint)"));
            }
            What::Picture if node.text.is_empty() => return Err(fault(n, "write: picture NAME (a prefab, or a .png in assets/ui)")),
            _ => {}
        }
        if kind.what == What::Choice {
            need("options", "options=Low|Medium|High")?;
        }
        if kind.name == "canvas" {
            node.text = format!("canvas:{}", node.text);
        }
        if let Some(i) = node.get("icon")
            && !i.contains('{')
            && crate::font::icon(i).is_none()
        {
            return Err(fault(n, format!("no icon '{i}'{}", near(i, crate::font::icon_names()))));
        }
        Ok(node)
    }
}

/// What is used without an id of its own goes by its words: "New game" is
/// `new_game`, a second one `new_game_2`.
fn name_by_text(n: &mut Node, ids: &mut Ids) {
    let used = matches!(
        n.kind.what,
        What::Button | What::Toggle | What::Slider | What::Choice | What::Input | What::Slot
    );
    if used && !n.named && !n.text.contains('{') {
        let words = n.text.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty());
        let slug = words.map(|w| w.to_lowercase()).collect::<Vec<_>>().join("_");
        if !slug.is_empty() && slug.len() <= 40 {
            let mut id = slug.clone();
            let mut k = 2;
            while ids.contains_key(&id) {
                id = format!("{slug}_{k}");
                k += 1;
            }
            ids.insert(id.clone(), vec![]);
            n.id = id;
        }
    }
    for k in &mut n.kids {
        name_by_text(k, ids);
    }
}

/// Is a setting's value well formed?
fn check(k: &str, v: &str) -> Result<(), String> {
    let num = || v.parse::<f32>().map(|_| ()).map_err(|_| format!("'{v}' is not a number"));
    let named = |of: &[&str]| {
        let (n, t) = v.split_once(',').unwrap_or((v, "0.3"));
        if !of.contains(&n) {
            return Err(format!("no '{n}': {}{}", of.join(", "), near(n, of.iter().copied())));
        }
        style::number(t, 0.0, 60.0).map(|_| ())
    };
    match k {
        "at" if !PLACES.contains(&v) => Err(format!("no place '{v}'{}", near(v, PLACES.iter().copied()))),
        "x" | "y" if v.starts_with('{') && v.ends_with('}') && v.len() > 2 => Ok(()),
        "x" | "y" | "delay" | "stagger" | "start" | "sweep" | "cols" | "step" | "letters" => num(),
        "enter" | "leave" => named(ENTERS),
        "loop" => named(LOOPS),
        "react" => match v.split_once(',') {
            Some((_, e)) if REACTS.contains(&e) => Ok(()),
            _ => Err(format!("write react=VALUE,EFFECT with one of {}", REACTS.join(", "))),
        },
        "set" if !v.contains(':') => Err("write set=NAME:WHAT".into()),
        "if" | "on" | "off" => crate::data::Cond::parse(v).map(|_| ()),
        _ if v.is_empty() => Err("nothing after '='".into()),
        _ => Ok(()),
    }
}

/// Read a screen. `find` gives looks by name (a game's own, then
/// [`crate::builtin_look`]).
pub fn parse(text: &str, find: Find) -> Result<Glass, Fault> {
    let ls = lines(text)?;
    let Some((n0, _, head)) = ls.first() else {
        return Err(fault(1, "an empty screen: start with glass NAME \"what it is\""));
    };
    let (Some(Token::Word(g)), Some(Token::Word(name))) = (head.first(), head.get(1)) else {
        return Err(fault(*n0, "a screen starts with: glass NAME \"what it is\""));
    };
    if g != "glass" || no_name(name) {
        return Err(fault(*n0, "a screen starts with: glass NAME \"what it is\""));
    }
    let about = match head.get(2) {
        Some(Token::Text(s)) => s.clone(),
        _ => String::new(),
    };
    // The look, colours and styles, wherever they stand.
    let mut look_name = ("plain".to_string(), *n0);
    let mut colours = Vec::new();
    for (n, _, t) in &ls[1..] {
        match (&t[0], t.get(1)) {
            (Token::Word(w), Some(Token::Word(l))) if w == "look" => look_name = (l.clone(), *n),
            (Token::Word(w), _) if w == "color" => {
                let mut c = Vec::new();
                let mut i = 1;
                while i < t.len() {
                    match (&t[i], t.get(i + 1)) {
                        (Token::Pair(a, b), _) => c.push((a.clone(), b.clone())),
                        (Token::Word(a), Some(Token::Word(b))) => {
                            c.push((a.clone(), b.clone()));
                            i += 1;
                        }
                        _ => return Err(fault(*n, "write: color NAME #rrggbb")),
                    }
                    i += 1;
                }
                colours.push((*n, c));
            }
            _ => {}
        }
    }
    let mut look = look_with(&look_name.0, &colours, find).map_err(|e| {
        if colours.iter().any(|c| c.0 == e.line) && e.line != 1 {
            return e;
        }
        let names = crate::LOOKS.iter().map(|l| l.0);
        fault(look_name.1, format!("{}{}", e.message, near(&look_name.0, names)))
    })?;
    for (n, _, t) in &ls[1..] {
        if t[0] == Token::Word("style".into()) {
            look.rules.push(style_line(*n, &t[1..], &look.colours)?);
        }
    }
    let mut r = Reader {
        look,
        count: 0,
        ids: Ids::new(),
        page: None,
    };
    let mut out = Glass {
        name: name.clone(),
        about,
        sort: Sort::Hud,
        look: Look::default(),
        nodes: vec![],
        pages: vec![],
        starts: BTreeMap::new(),
        preview: BTreeMap::new(),
    };
    let mut sort = None;
    // Open things, from the outermost: indent and node.
    let mut open: Vec<(usize, Node)> = Vec::new();
    fn close(open: &mut Vec<(usize, Node)>, out: &mut Glass) {
        let (_, n) = open.pop().unwrap();
        match open.last_mut() {
            Some((_, p)) => p.kids.push(n),
            None => match out.pages.last_mut() {
                Some(p) => p.nodes.push(n),
                None => out.nodes.push(n),
            },
        }
    }
    for (n, indent, t) in &ls[1..] {
        match &t[0] {
            Token::Word(w) if ["look", "color", "style"].contains(&w.as_str()) => continue,
            Token::Word(w) if w == "hud" && t.len() == 1 => {
                sort = Some(Sort::Hud);
                continue;
            }
            Token::Word(w) if w == "menu" && t.len() == 1 => {
                sort = Some(Sort::Menu);
                continue;
            }
            Token::Word(w) if w == "margin" => {
                let Some(Token::Word(v)) = t.get(1) else {
                    return Err(fault(*n, "write: margin 48"));
                };
                r.look.margin = style::number(v, 0.0, 400.0).map_err(|m| fault(*n, m))?;
                continue;
            }
            Token::Word(w) if w == "preview" => {
                for x in &t[1..] {
                    let Token::Pair(k, v) = x else {
                        return Err(fault(*n, "write: preview health=72 name=\"Mira\" items=[...]"));
                    };
                    let v = if v.starts_with(['[', '{']) {
                        serde_json::from_str(v).map_err(|e| fault(*n, format!("{k}: {e}")))?
                    } else {
                        serde_json::from_str(v)
                            .ok()
                            .filter(|j: &serde_json::Value| j.is_number() || j.is_boolean())
                            .unwrap_or_else(|| v.as_str().into())
                    };
                    out.preview.insert(k.clone(), v);
                }
                continue;
            }
            Token::Word(w) if w == "page" => {
                while !open.is_empty() {
                    close(&mut open, &mut out);
                }
                let Some(Token::Word(p)) = t.get(1) else {
                    return Err(fault(*n, "write: page NAME"));
                };
                if out.pages.iter().any(|x| x.name == *p) {
                    return Err(fault(*n, format!("two pages called '{p}'")));
                }
                r.page = Some(p.clone());
                out.pages.push(Page {
                    name: p.clone(),
                    nodes: vec![],
                });
                continue;
            }
            _ => {}
        }
        while open.last().is_some_and(|o| o.0 >= *indent) {
            close(&mut open, &mut out);
        }
        let around: Vec<&Node> = open.iter().map(|o| &o.1).collect();
        let node = r.node(*n, t, &around)?;
        if let Some((_, p)) = open.last()
            && !matches!(p.kind.what, What::Box | What::Button)
        {
            return Err(fault(*n, format!("a {} holds nothing; put both in a row or col", p.kind.name)));
        }
        open.push((*indent, node));
    }
    while !open.is_empty() {
        close(&mut open, &mut out);
    }
    if r.count == 0 {
        return Err(fault(*n0, "nothing on the screen yet: add a text, bar, panel, button ..."));
    }
    for x in out.nodes.iter_mut().chain(out.pages.iter_mut().flat_map(|p| p.nodes.iter_mut())) {
        name_by_text(x, &mut r.ids);
    }
    // Pages and ids that clicks and the focus name.
    let pages: Vec<String> = out.pages.iter().map(|p| p.name.clone()).collect();
    let mut wrong = None;
    out.each(&mut |x| {
        if let Some(g) = x.get("go")
            && g != "back"
            && !pages.iter().any(|p| p == g)
            && wrong.is_none()
        {
            wrong = Some(fault(x.line, format!("no page '{g}'{}", near(g, pages.iter().map(|p| p.as_str())))));
        }
        for m in crate::data::marks(&x.text) {
            if let Err(e) = style::ink(m, &r.look.colours)
                && wrong.is_none()
            {
                wrong = Some(fault(x.line, format!("<{m}>...</> colours words: {e}")));
            }
        }
        for d in ["up", "down", "left", "right"] {
            if let Some(i) = x.get(d)
                && !r.ids.contains_key(i)
                && wrong.is_none()
            {
                wrong = Some(fault(
                    x.line,
                    format!("{d}={i}: nothing has that id{}", near(i, r.ids.keys().map(|k| k.as_str()))),
                ));
            }
        }
    });
    if let Some(f) = wrong {
        return Err(f);
    }
    let mut starts = BTreeMap::new();
    out.each(&mut |x| {
        if x.kind.name == "tab"
            && let Some((k, v)) = x.get("set").and_then(|s| s.split_once(':'))
            && !v.contains('{')
        {
            starts.entry(k.to_string()).or_insert(v.to_string());
        }
    });
    out.starts = starts;
    let mut clicks = false;
    out.each(&mut |x| clicks |= x.kind.what == What::Button && !x.has("key") || x.kind.what == What::Input);
    out.sort = sort.unwrap_or(if clicks { Sort::Menu } else { Sort::Hud });
    out.look = r.look;
    Ok(out)
}

impl Glass {
    /// Does it take the mouse (a menu), or stand over the game (a HUD)?
    pub fn is_menu(&self) -> bool {
        self.sort == Sort::Menu
    }

    /// Every node, parents first.
    pub fn each<'a>(&'a self, f: &mut dyn FnMut(&'a Node)) {
        fn go<'a>(n: &'a [Node], f: &mut dyn FnMut(&'a Node)) {
            for x in n {
                f(x);
                go(&x.kids, f);
            }
        }
        go(&self.nodes, f);
        for p in &self.pages {
            go(&p.nodes, f);
        }
    }

    pub fn find(&self, id: &str) -> Option<&Node> {
        let mut out = None;
        self.each(&mut |n| {
            if n.id == id {
                out = Some(n);
            }
        });
        out
    }

    /// Names of the values it reads, sorted (not the ones it sets itself).
    pub fn values(&self) -> Vec<String> {
        let mut all = std::collections::BTreeSet::new();
        let mut own = std::collections::BTreeSet::new();
        type Names = std::collections::BTreeSet<String>;
        fn add(s: &str, inside: &[String], all: &mut Names) {
            let s = s.split('.').next().unwrap_or(s);
            if !["", "i", "true", "false"].contains(&s) && !inside.iter().any(|i| i == s) && s.parse::<f64>().is_err() {
                all.insert(s.to_string());
            }
        }
        fn go(n: &[Node], inside: &mut Vec<String>, all: &mut Names, own: &mut Names) {
            for x in n {
                if let Some(e) = x.get("each") {
                    add(e, inside, all);
                }
                let entry = x.has("each").then(|| x.get("as").unwrap_or("it").to_string());
                inside.extend(entry.clone());
                for t in [Some(x.text.as_str()), x.get("tip"), x.get("icon"), x.get("say")]
                    .into_iter()
                    .flatten()
                {
                    crate::data::names(t).iter().for_each(|n| add(n, inside, all));
                }
                for (_, v) in &x.sizes {
                    crate::data::names(v).iter().for_each(|n| add(n, inside, all));
                }
                for k in ["value", "max", "min"] {
                    if let Some(v) = x.get(k) {
                        add(v, inside, all);
                    }
                }
                for k in ["if", "on", "off"] {
                    if let Some(c) = x.get(k).and_then(|c| crate::data::Cond::parse(c).ok()) {
                        c.names().iter().for_each(|n| add(n, inside, all));
                    }
                }
                if let Some((v, _)) = x.get("react").and_then(|r| r.split_once(',')) {
                    add(v, inside, all);
                }
                if let Some((v, _)) = x.get("set").and_then(|r| r.split_once(':')) {
                    own.insert(v.to_string());
                }
                go(&x.kids, inside, all, own);
                if entry.is_some() {
                    inside.pop();
                }
            }
        }
        let mut inside = Vec::new();
        go(&self.nodes, &mut inside, &mut all, &mut own);
        for p in &self.pages {
            go(&p.nodes, &mut inside, &mut all, &mut own);
        }
        all.into_iter().filter(|n| !own.contains(n)).collect()
    }
}
