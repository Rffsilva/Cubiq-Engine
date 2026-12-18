//! Runtime errors made fixable: calls go through `xpcall` with a handler
//! that records where in the game scripts the error happened (a traceback
//! without engine frames), and the message is put in plain words with the
//! source line, the event being handled and its argument values.

use std::sync::{Arc, Mutex};

use mlua::{Function, Lua, MultiValue, Value};

/// Most traceback frames shown.
pub(crate) const MAX_FRAMES: usize = 8;

/// Calls Luau functions, keeping a traceback of game-script frames when
/// they fail.
pub(crate) struct Tracer {
    xpcall: Function,
    handler: Function,
    frames: Arc<Mutex<Vec<String>>>,
}

/// A failed call: the error and where it happened (innermost first).
pub(crate) struct Failure {
    pub error: mlua::Error,
    pub frames: Vec<String>,
}

impl Tracer {
    pub fn new(lua: &Lua) -> mlua::Result<Self> {
        let frames = Arc::new(Mutex::new(Vec::new()));
        let rec = frames.clone();
        let handler = lua.create_function(move |lua, e: Value| {
            let mut v = Vec::new();
            for level in 0..64 {
                let Some(f) = lua.inspect_stack(level, |d| {
                    let src = d.source().short_src.map(|s| s.to_string()).unwrap_or_default();
                    let line = d.current_line();
                    let name = d.names().name.map(|n| n.to_string());
                    (src, line, name)
                }) else {
                    break;
                };
                if let (src, Some(line), name) = f
                    && src.starts_with("scripts/")
                {
                    let what = match name {
                        Some(n) => format!("in function '{n}'"),
                        None => "in a function".into(),
                    };
                    let s = format!("{src}:{line} {what}");
                    if v.last() != Some(&s) {
                        v.push(s);
                    }
                }
            }
            *rec.lock().unwrap() = v;
            Ok(e)
        })?;
        Ok(Self {
            xpcall: lua.globals().get("xpcall")?,
            handler,
            frames,
        })
    }

    /// Call `f(args...)`; on failure, the error and its game-script frames.
    pub fn call(&self, f: &Function, args: MultiValue) -> Result<(), Failure> {
        self.frames.lock().unwrap().clear();
        let r: mlua::Result<MultiValue> = self.xpcall.call((f.clone(), self.handler.clone(), args));
        let take = || std::mem::take(&mut *self.frames.lock().unwrap());
        match r {
            Ok(mut v) => match v.pop_front() {
                Some(Value::Boolean(false)) => Err(Failure {
                    error: error_of(v.pop_front().unwrap_or(Value::Nil)),
                    frames: take(),
                }),
                _ => Ok(()),
            },
            Err(error) => Err(Failure { error, frames: take() }),
        }
    }
}

/// The error a failed `xpcall` returned.
fn error_of(v: Value) -> mlua::Error {
    match v {
        Value::Error(e) => *e,
        Value::String(s) => {
            let s = s.to_string_lossy();
            if s == "not enough memory" {
                mlua::Error::MemoryError(s)
            } else {
                mlua::Error::RuntimeError(s)
            }
        }
        Value::Nil => mlua::Error::RuntimeError("error(nil) was raised".into()),
        other => mlua::Error::RuntimeError(format!(
            "an error value that is not a string was raised ({}); pass a string to error()",
            other.type_name()
        )),
    }
}

/// A Lua value for an error message: `12`, `"goal"`, `nil`, `table`.
pub(crate) fn show_value(v: &Value, entity: &dyn Fn(u32) -> Option<String>) -> String {
    let id = |n: f64| (n >= 0.0 && n.fract() == 0.0 && n < u32::MAX as f64).then_some(n as u32);
    match v {
        Value::Nil => "nil".into(),
        Value::Boolean(b) => b.to_string(),
        Value::Integer(n) => match id(*n as f64).and_then(entity) {
            Some(e) => format!("{n} ({e})"),
            None => n.to_string(),
        },
        Value::Number(n) => match id(*n).and_then(entity) {
            Some(e) => format!("{n} ({e})"),
            None => format!("{}", (n * 1000.0).round() / 1000.0),
        },
        Value::String(s) => {
            let s = s.to_string_lossy();
            if s.chars().count() > 40 {
                format!("\"{}...\"", s.chars().take(40).collect::<String>())
            } else {
                format!("\"{s}\"")
            }
        }
        Value::Table(t) => match t.raw_get::<Option<u32>>("id").ok().flatten() {
            Some(id) => format!("self (entity {id}{})", entity(id).map(|e| format!(", {e}")).unwrap_or_default()),
            None => "a table".into(),
        },
        Value::Function(_) => "a function".into(),
        other => other.type_name().to_string(),
    }
}

/// Plain words for a runtime error message (without its `script:line: `
/// prefix): the message to show and a hint. `line` is the source line it
/// happened on, if known.
pub(crate) fn explain(msg: &str, line: Option<&str>) -> (String, Option<String>) {
    let h = |s: String| Some(s);
    // A game function was given the wrong thing.
    if let Some(rest) = msg.strip_prefix("bad argument #") {
        let n = rest.split(':').next().unwrap_or("?").trim();
        let from = rest
            .split("converting Lua ")
            .nth(1)
            .and_then(|r| r.split(' ').next())
            .unwrap_or("a value");
        let to = rest.split(" to ").nth(1).and_then(|r| r.split([' ', '(']).next()).unwrap_or("");
        let want = match to {
            "u8" | "u16" | "u32" | "u64" | "i8" | "i16" | "i32" | "i64" | "f32" | "f64" | "usize" | "isize" | "Integer" | "Number" => {
                "a number"
            }
            "String" | "str" => "a string",
            "Table" => "a table",
            "Function" => "a function",
            "bool" | "Boolean" => "a boolean",
            _ => "something else",
        };
        let mut calls: Vec<&str> = line
            .map(|l| {
                l.match_indices("game.")
                    .filter_map(|(k, _)| {
                        let f = &l[k + 5..];
                        let end = f.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(f.len());
                        f[end..].trim_start().starts_with(['(', '{', '"', '\'']).then_some(&f[..end])
                    })
                    .collect()
            })
            .unwrap_or_default();
        // The error is not from registering a handler on the same line.
        if calls.len() > 1 {
            calls.retain(|f| !matches!(*f, "on" | "after" | "every"));
        }
        let who = match calls.as_slice() {
            [f] => format!("game.{f}: "),
            _ => String::new(),
        };
        let hint = if from == "nil" {
            "a variable is nil here: a misspelled name, a value never set, or a function that returned nil (game.find and game.entity do when the entity does not exist)".to_string()
        } else {
            "see the function's arguments in the scripting reference".to_string()
        };
        return (format!("{who}argument {n} should be {want}, but it is {from}"), h(hint));
    }
    if let Some(k) = msg.strip_prefix("attempt to index nil with ") {
        return (
            msg.to_string(),
            h(format!(
                "something is nil where a table was expected (reading {k}); game.entity(id) is nil once the entity is gone and game.find(name) is nil when there is none: check with `if x then ... end`"
            )),
        );
    }
    if msg.starts_with("attempt to call a nil value") {
        return (
            msg.to_string(),
            h("calling something that does not exist: a misspelled function name, a `local function` defined below the line that calls it, or a method missing from a table".into()),
        );
    }
    if msg.starts_with("attempt to call missing method") {
        return (
            msg.to_string(),
            h("the table has no such function; check the name and use `.` for plain functions".into()),
        );
    }
    if msg.starts_with("attempt to perform arithmetic") && msg.contains("nil") {
        return (
            msg.to_string(),
            h("a value in this sum is nil; game.prop is nil for a property never set: use `(game.prop(id, \"points\") or 0)`".into()),
        );
    }
    if msg.starts_with("attempt to concatenate") {
        return (
            msg.to_string(),
            h("`..` joins strings and numbers only: use tostring(x), and check for nil".into()),
        );
    }
    if msg.starts_with("attempt to compare") {
        return (msg.to_string(), h("one side of the comparison is nil or of another type".into()));
    }
    if msg.contains("attempt to modify a readonly table") {
        return (
            msg.to_string(),
            h("`game`, `math` and the standard libraries are read-only; keep your own values in locals or tables".into()),
        );
    }
    (msg.to_string(), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_messages_in_plain_words() {
        let (m, h) = explain(
            "bad argument #2: error converting Lua boolean to String (expected string or number)",
            Some("  game.tell(p, true)"),
        );
        assert_eq!(m, "game.tell: argument 2 should be a string, but it is boolean");
        assert!(h.is_some());
        let (m, h) = explain("attempt to call a nil value", None);
        assert_eq!(m, "attempt to call a nil value");
        assert!(h.unwrap().starts_with("calling something that does not exist"));
        let (_, h) = explain("attempt to perform arithmetic (add) on nil and number", None);
        assert!(h.unwrap().contains("(game.prop(id, \"points\") or 0)"));
        let (_, h) = explain("attempt to concatenate nil with string", None);
        assert!(h.unwrap().contains("tostring(x)"));
        let (_, h) = explain("attempt to compare number < nil", None);
        assert!(h.unwrap().starts_with("one side of the comparison is nil"));
        assert_eq!(explain("boom", None), ("boom".to_string(), None));
    }

    #[test]
    fn tracer_keeps_game_script_frames() {
        let lua = Lua::new();
        let t = Tracer::new(&lua).unwrap();
        let f: Function = lua
            .load("local function inner(t) return t.x.y end\nlocal function outer() return inner({}) end\nreturn function() outer() end")
            .set_name("=scripts/m.luau")
            .call(())
            .unwrap();
        let fail = t.call(&f, MultiValue::new()).unwrap_err();
        assert!(fail.error.to_string().contains("attempt to index nil with 'y'"), "{}", fail.error);
        assert_eq!(
            fail.frames,
            [
                "scripts/m.luau:1 in function 'inner'",
                "scripts/m.luau:2 in function 'outer'",
                "scripts/m.luau:3 in a function"
            ]
        );
        assert!(t.call(&f, MultiValue::new()).is_err());
        let ok: Function = lua.load("return function() end").call(()).unwrap();
        assert!(t.call(&ok, MultiValue::new()).is_ok());
    }
}
