//! Values a screen shows: names with dots, conditions, text with values
//! filled in.

use std::collections::BTreeMap;

use serde_json::Value;

pub type Values = BTreeMap<String, Value>;

/// Values seen from inside a list: its entry first, then what the screen
/// set itself, then the game's.
#[derive(Clone, Copy)]
pub struct Scope<'a> {
    pub game: &'a Values,
    pub own: &'a Values,
    pub entry: Option<&'a Entry<'a>>,
}

pub struct Entry<'a> {
    pub name: &'a str,
    pub value: &'a Value,
    /// From 1.
    pub i: usize,
    pub outer: Option<&'a Entry<'a>>,
}

impl<'a> Scope<'a> {
    pub fn get(&self, name: &str) -> Option<Value> {
        let name = name.trim();
        if let Ok(n) = name.parse::<f64>() {
            return serde_json::Number::from_f64(n).map(Value::Number);
        }
        let mut parts = name.split('.');
        let first = parts.next()?;
        let mut e = self.entry;
        let mut at: Option<&Value> = None;
        while let Some(x) = e {
            if first == "i" {
                return Some(Value::from(x.i));
            }
            if first == x.name {
                at = Some(x.value);
                break;
            }
            e = x.outer;
        }
        // A whole name with dots may be a value of its own.
        if at.is_none()
            && let Some(v) = self.own.get(name).or_else(|| self.game.get(name))
        {
            return Some(v.clone());
        }
        let mut at = at.or_else(|| self.own.get(first)).or_else(|| self.game.get(first))?;
        for p in parts {
            at = match at {
                Value::Array(a) => a.get(p.parse::<usize>().ok()?.checked_sub(1)?)?,
                o => o.get(p)?,
            };
        }
        Some(at.clone())
    }

    pub fn num(&self, name: &str) -> Option<f64> {
        match self.get(name)? {
            Value::Number(n) => n.as_f64(),
            Value::Bool(b) => Some(b as i32 as f64),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
}

pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(Value::String(s)) => !s.is_empty() && s != "false",
        Some(Value::Array(a)) => !a.is_empty(),
        Some(_) => true,
    }
}

/// `a`, `!a`, `a=3`, `a!=x`, `a>3`, `a<=b`, joined by `&` (all) or `|` (any).
#[derive(Clone, Debug, PartialEq)]
pub struct Cond {
    any: Vec<Vec<(String, &'static str, String)>>,
}

const OPS: &[&str] = &["!=", ">=", "<=", "=", ">", "<"];

impl Cond {
    pub fn parse(s: &str) -> Result<Self, String> {
        let mut any = Vec::new();
        for alt in s.split('|') {
            let mut all = Vec::new();
            for c in alt.split('&') {
                let c = c.trim();
                let op = OPS
                    .iter()
                    .filter_map(|o| c.find(o).map(|i| (i, *o)))
                    .min_by_key(|x| (x.0, -(x.1.len() as i32)));
                let t = match op {
                    Some((i, o)) if i > 0 => (c[..i].trim().to_string(), o, c[i + o.len()..].trim().to_string()),
                    _ => match c.strip_prefix('!') {
                        Some(n) => (n.to_string(), "!", String::new()),
                        None => (c.to_string(), "", String::new()),
                    },
                };
                let word = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_alphanumeric() || "_-.".contains(c));
                if !word(&t.0) {
                    return Err(format!(
                        "'{s}': write a value name, !name, or name with =, !=, >, <, >=, <= and what it is compared with"
                    ));
                }
                all.push(t);
            }
            any.push(all);
        }
        Ok(Self { any })
    }

    pub fn holds(&self, s: &Scope) -> bool {
        self.any.iter().any(|all| {
            all.iter().all(|(a, op, b)| match *op {
                "" => truthy(s.get(a).as_ref()),
                "!" => !truthy(s.get(a).as_ref()),
                op => {
                    let x = s.get(a);
                    // The other side is a value of that name, or the word itself.
                    let y = s.get(b).unwrap_or_else(|| Value::from(b.as_str()));
                    let n = |v: &Value| match v {
                        Value::Number(n) => n.as_f64(),
                        Value::String(s) => s.parse().ok(),
                        Value::Bool(b) => Some(*b as i32 as f64),
                        _ => None,
                    };
                    let (nx, ny) = (x.as_ref().and_then(n), n(&y));
                    let same = match (nx, ny) {
                        (Some(a), Some(b)) => a == b,
                        _ => plain(x.as_ref().unwrap_or(&Value::Null)) == plain(&y),
                    };
                    match (op, nx, ny) {
                        ("=", ..) => same,
                        ("!=", ..) => !same,
                        (">", Some(a), Some(b)) => a > b,
                        ("<", Some(a), Some(b)) => a < b,
                        (">=", Some(a), Some(b)) => a >= b,
                        ("<=", Some(a), Some(b)) => a <= b,
                        _ => false,
                    }
                }
            })
        })
    }

    pub fn names(&self) -> Vec<String> {
        self.any.iter().flatten().map(|c| c.0.clone()).collect()
    }
}

/// A value as text: whole numbers without ".0".
pub fn plain(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", f as i64),
            Some(f) => format!("{f:.2}").trim_end_matches('0').trim_end_matches('.').to_string(),
            None => n.to_string(),
        },
        Value::Null => String::new(),
        o => o.to_string(),
    }
}

/// `{gold:,}` 12,480; `{t:clock}` 2:05; `{x:%}` 40%; `{x:0.0}` 1.5;
/// `{n:00}` 07; `{n:+}` +12; `{n:roman}` IV; `{n:short}` 12.4K.
fn shaped(v: &Value, how: &str) -> String {
    let Some(n) = (match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }) else {
        return plain(v);
    };
    let commas = |n: f64| {
        let s = format!("{}", n.abs().round() as i64);
        let mut o = String::new();
        for (i, c) in s.chars().enumerate() {
            if i > 0 && (s.len() - i) % 3 == 0 {
                o.push(',');
            }
            o.push(c);
        }
        if n < 0.0 { format!("-{o}") } else { o }
    };
    match how {
        "," => commas(n),
        "+" => format!("{}{}", if n >= 0.0 { "+" } else { "" }, plain(v)),
        "%" => format!("{}%", (n * 100.0).round() as i64),
        "clock" => {
            let t = n.max(0.0) as i64;
            if t >= 3600 {
                format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
            } else {
                format!("{}:{:02}", t / 60, t % 60)
            }
        }
        "short" => match n.abs() {
            a if a >= 1e9 => format!("{:.1}B", n / 1e9),
            a if a >= 1e6 => format!("{:.1}M", n / 1e6),
            a if a >= 1e4 => format!("{:.1}K", n / 1e3),
            _ => commas(n),
        },
        "roman" => {
            let mut k = n.clamp(0.0, 3999.0) as i64;
            let mut o = String::new();
            for (v, s) in [
                (1000, "M"),
                (900, "CM"),
                (500, "D"),
                (400, "CD"),
                (100, "C"),
                (90, "XC"),
                (50, "L"),
                (40, "XL"),
                (10, "X"),
                (9, "IX"),
                (5, "V"),
                (4, "IV"),
                (1, "I"),
            ] {
                while k >= v {
                    o.push_str(s);
                    k -= v;
                }
            }
            o
        }
        h if !h.is_empty() && h.chars().all(|c| c == '0') => format!("{:0w$}", n.round() as i64, w = h.len()),
        h if h.starts_with("0.") => format!("{:.*}", h.len() - 2, n),
        _ => plain(v),
    }
}

/// Text with its values filled in; `{{` is a brace.
pub fn fill(text: &str, get: &dyn Fn(&str) -> Option<Value>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        if let Some(r) = rest.strip_prefix('{') {
            out.push('{');
            rest = r;
            continue;
        }
        let Some(j) = rest.find('}') else {
            out.push('{');
            break;
        };
        let (name, how) = rest[..j].split_once(':').unwrap_or((&rest[..j], ""));
        if let Some(v) = get(name) {
            out.push_str(&shaped(&v, how));
        }
        rest = &rest[j + 1..];
    }
    out.push_str(rest);
    out
}

/// The first `<colour>` of a text that a `</>` ends: where it starts, its
/// name, what it holds, and where the text goes on.
fn mark(text: &str) -> Option<(usize, &str, &str, usize)> {
    let mut from = 0;
    while let Some(i) = text[from..].find('<').map(|i| i + from) {
        let rest = &text[i + 1..];
        if let Some(j) = rest.find('>') {
            let name = &rest[..j];
            let sound = !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '#' | '/' | '-'));
            if sound
                && !name.starts_with('/')
                && let Some(k) = rest[j + 1..].find("</>")
            {
                return Some((i, name, &rest[j + 1..j + 1 + k], i + 1 + j + 1 + k + 3));
            }
        }
        from = i + 1;
    }
    None
}

/// Names of the colours a text gives some of its words (`<gold>40</>`).
pub fn marks(mut text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    while let Some((_, name, _, end)) = mark(text) {
        out.push(name);
        text = &text[end..];
    }
    out
}

/// A text without its colours, and which characters (from, to) have one.
/// What names no colour stays as it is.
pub fn coloured(text: &str, colour: &dyn Fn(&str) -> Option<crate::paint::Rgba>) -> (String, Vec<(usize, usize, crate::paint::Rgba)>) {
    let (mut out, mut inks, mut n, mut rest) = (String::new(), Vec::new(), 0, text);
    while let Some((i, name, inside, end)) = mark(rest) {
        match colour(name) {
            Some(c) => {
                out.push_str(&rest[..i]);
                out.push_str(inside);
                let from = n + rest[..i].chars().count();
                n = from + inside.chars().count();
                inks.push((from, n, c));
            }
            None => {
                out.push_str(&rest[..end]);
                n += rest[..end].chars().count();
            }
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    (out, inks)
}

/// The value names a text shows.
pub fn names(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        rest = &rest[i + 1..];
        if let Some(r) = rest.strip_prefix('{') {
            rest = r;
            continue;
        }
        let Some(j) = rest.find('}') else { break };
        out.push(rest[..j].split(':').next().unwrap_or("").to_string());
        rest = &rest[j + 1..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_conditions_and_text() {
        let game: Values = serde_json::from_value(json!({"gold": 12480, "hp": 30, "max": 100, "class": "mage",
            "party": [{"name": "Mira", "hp": 4}], "t": 125, "on": true, "r": 0.4}))
        .unwrap();
        let own = Values::from([("tab".to_string(), json!("stats"))]);
        let e = json!({"n": "axe", "left": 2});
        let entry = Entry {
            name: "it",
            value: &e,
            i: 3,
            outer: None,
        };
        let s = Scope {
            game: &game,
            own: &own,
            entry: Some(&entry),
        };
        let f = |t: &str| fill(t, &|n| s.get(n));
        assert_eq!(
            f("{gold:,} {t:clock} {r:%} {hp:0000} {it.n} {i} {party.1.name} {{x}"),
            "12,480 2:05 40% 0030 axe 3 Mira {x}"
        );
        assert_eq!(f("{gold:short} {i:roman} {hp:+} {none}|"), "12.5K III +30 |");
        for (c, want) in [
            ("on", true),
            ("!on", false),
            ("hp<50&class=mage", true),
            ("hp>=max|tab=stats", true),
            ("class!=mage", false),
            ("it.left>1", true),
            ("missing", false),
            ("missing=3", false),
        ] {
            assert_eq!(Cond::parse(c).unwrap().holds(&s), want, "{c}");
        }
        assert!(Cond::parse("a b").is_err());
    }
}
