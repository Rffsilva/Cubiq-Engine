//! Looking into a running game's scripts, for tools and tests: code run
//! beside a script sees that script's own `local` variables by name.
//!
//! Luau keeps the locals a function uses with that function (its
//! upvalues), so the variables of a script are found by walking from the
//! functions the game holds (handlers, timers, methods) through the ones
//! they call. A local that no living function uses is gone.

use std::ffi::{CStr, c_int};

use mlua::{Function, Lua, Table, Value, ffi};

/// Most functions looked through.
const MAX_FUNCTIONS: usize = 4_000;
/// Most variables one function can hold (Luau's own limit).
const MAX_HELD: c_int = 255;

/// A variable of a script and the functions that hold it.
pub(crate) struct Var {
    pub name: String,
    at: Vec<(Function, c_int)>,
}

/// The `n`th variable a script function holds: its name and value.
fn held(lua: &Lua, f: &Function, n: c_int) -> Option<(String, Value)> {
    let mut name = None;
    // SAFETY: the function is argument 1; what lua_getupvalue pushes is the
    // one result left, and its name is copied before anything can free it.
    let v: mlua::Result<Value> = unsafe {
        lua.exec_raw(f.clone(), |state| {
            let p = ffi::lua_getupvalue(state, 1, n);
            if p.is_null() {
                ffi::lua_pushnil(state);
            } else {
                name = Some(CStr::from_ptr(p).to_string_lossy().into_owned());
            }
            ffi::lua_remove(state, 1);
        })
    };
    Some((name?, v.ok()?))
}

/// Change the `n`th variable a script function holds.
fn hold(lua: &Lua, f: &Function, n: c_int, v: &Value) -> mlua::Result<()> {
    // SAFETY: arguments are the function and the value on top, which
    // lua_setupvalue pops; the function is taken off after it.
    unsafe {
        lua.exec_raw((f.clone(), v.clone()), |state| {
            if ffi::lua_setupvalue(state, 1, n).is_null() {
                ffi::lua_settop(state, 1);
            }
            ffi::lua_remove(state, 1);
        })
    }
}

/// Is this a function written in the script (and not the engine's)?
fn written_in(f: &Function, chunk: &str) -> bool {
    let i = f.info();
    i.what == "Lua" && i.short_src.as_deref() == Some(chunk)
}

/// The variables of the script `chunk` ("scripts/main.luau") that the
/// functions reached from `roots` hold, nearest first.
pub(crate) fn variables(lua: &Lua, chunk: &str, roots: Vec<Function>) -> Vec<Var> {
    let mut vars: Vec<Var> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut queue: std::collections::VecDeque<Function> = roots.into();
    while let Some(f) = queue.pop_front() {
        if !written_in(&f, chunk) || seen.len() >= MAX_FUNCTIONS || !seen.insert(f.to_pointer() as usize) {
            continue;
        }
        for n in 1..=MAX_HELD {
            let Some((name, v)) = held(lua, &f, n) else { break };
            match &v {
                Value::Function(g) => queue.push_back(g.clone()),
                Value::Table(t) => queue.extend(functions(t)),
                _ => {}
            }
            if name.is_empty() {
                continue;
            }
            match vars.iter_mut().find(|x| x.name == name) {
                Some(x) => x.at.push((f.clone(), n)),
                None => vars.push(Var {
                    name,
                    at: vec![(f.clone(), n)],
                }),
            }
        }
    }
    vars
}

/// The functions in a table (a script's own list of helpers).
pub(crate) fn functions(t: &Table) -> Vec<Function> {
    t.pairs::<Value, Value>()
        .take(1_000)
        .filter_map(|p| match p {
            Ok((_, Value::Function(f))) => Some(f),
            _ => None,
        })
        .collect()
}

impl Var {
    pub fn get(&self, lua: &Lua) -> Value {
        self.at.first().and_then(|(f, n)| held(lua, f, *n)).map_or(Value::Nil, |x| x.1)
    }

    fn set(&self, lua: &Lua, v: &Value) -> mlua::Result<()> {
        // Another local of the same name in an inner block holds something
        // else: only what holds the same value changes.
        let old = self.get(lua);
        let put = || {
            for (f, n) in &self.at {
                if held(lua, f, *n).is_some_and(|x| x.1 == old) {
                    hold(lua, f, *n, v)?;
                }
            }
            Ok(())
        };
        if matches!(
            v,
            Value::Nil | Value::Boolean(_) | Value::Integer(_) | Value::Number(_) | Value::Vector(_)
        ) {
            return put();
        }
        // lua_setupvalue tells the collector about the function, not about
        // the variable functions share. If that was already looked through
        // in a collection under way, the new table would be freed while in
        // use: so finish the collection first and start none until it is in.
        lua.gc_collect()?;
        lua.gc_stop();
        let r = put();
        lua.gc_restart();
        r
    }
}

/// A table of names for code: the script's variables first, then what the
/// script itself sees (`game`, `require`, its globals). `source`: the
/// script's text, to tell a local that is built in from a new name.
pub(crate) fn environment(lua: &Lua, vars: Vec<Var>, me: Option<Table>, script: Table, source: String) -> mlua::Result<Table> {
    let env = lua.create_table()?;
    if let Some(me) = me {
        env.raw_set("self", me)?;
    }
    let vars = std::sync::Arc::new(vars);
    let mt = lua.create_table()?;
    let (v, s, src) = (vars.clone(), script.clone(), source.clone());
    mt.raw_set(
        "__index",
        lua.create_function(move |lua, (_, k): (Table, String)| match v.iter().find(|x| x.name == k) {
            Some(x) => Ok(x.get(lua)),
            None => match s.get::<Value>(k.as_str())? {
                Value::Nil if built_in(&src, &k) => Err(not_held(&k)),
                v => Ok(v),
            },
        })?,
    )?;
    mt.raw_set(
        "__newindex",
        lua.create_function(
            move |lua, (_, k, new): (Table, String, Value)| match vars.iter().find(|x| x.name == k) {
                Some(x) => x.set(lua, &new),
                None if built_in(&source, &k) => Err(not_held(&k)),
                None => script.set(k, new),
            },
        )?,
    )?;
    env.set_metatable(Some(mt))?;
    Ok(env)
}

/// Is `name` a local at the top of the script (its lines start with
/// `local`)?
fn built_in(source: &str, name: &str) -> bool {
    source.lines().filter_map(|l| l.strip_prefix("local ")).any(|l| {
        l.split('=')
            .next()
            .unwrap_or("")
            .trim_start_matches("function ")
            .split([',', '('])
            .any(|w| w.split(':').next().unwrap_or("").trim() == name)
    })
}

fn not_held(name: &str) -> mlua::Error {
    mlua::Error::RuntimeError(format!(
        "'{name}' is a local of the script that can't be reached in the running game: it never changes there (its value is built into the code), or nothing that runs now uses it. Change it in the script (script_write), or keep it in a table"
    ))
}

/// Longest text of a value.
const MAX_TEXT: usize = 6_000;

/// A value written out, tables with what is in them.
pub(crate) fn write_out(v: &Value) -> String {
    let mut out = String::new();
    write(v, 0, &mut out);
    if out.len() > MAX_TEXT {
        let mut end = MAX_TEXT;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
        out += "... (cut: ask for a part of it)";
    }
    out
}

fn write(v: &Value, depth: usize, out: &mut String) {
    if out.len() > MAX_TEXT {
        return;
    }
    match v {
        Value::Nil => *out += "nil",
        Value::Boolean(b) => *out += &b.to_string(),
        Value::Integer(n) => *out += &n.to_string(),
        Value::Number(n) => *out += &((n * 10_000.0).round() / 10_000.0).to_string(),
        Value::String(s) => *out += &format!("{:?}", s.to_string_lossy()),
        Value::Vector(p) => *out += &format!("({}, {}, {})", p.x(), p.y(), p.z()),
        Value::Table(_) if depth >= 4 => *out += "{...}",
        Value::Table(t) => {
            let len = t.raw_len();
            let mut parts = 0;
            *out += "{";
            for i in 1..=len {
                if out.len() > MAX_TEXT {
                    return;
                }
                if parts > 0 {
                    *out += ", ";
                }
                parts += 1;
                write(&t.raw_get(i).unwrap_or(Value::Nil), depth + 1, out);
            }
            let mut rest: Vec<(String, Value)> = t
                .pairs::<Value, Value>()
                .flatten()
                .filter(|(k, _)| !matches!(k, Value::Integer(i) if (1..=len as i64).contains(i)))
                .filter(|(k, _)| !matches!(k, Value::Number(n) if n.fract() == 0.0 && *n >= 1.0 && *n <= len as f64))
                .map(|(k, v)| match k {
                    Value::String(s) => (s.to_string_lossy(), v),
                    k => (format!("[{}]", write_out(&k)), v),
                })
                .collect();
            rest.sort_by(|a, b| a.0.cmp(&b.0));
            for (k, v) in rest {
                if out.len() > MAX_TEXT {
                    return;
                }
                if parts > 0 {
                    *out += ", ";
                }
                parts += 1;
                *out += &format!("{k} = ");
                write(&v, depth + 1, out);
            }
            *out += "}";
        }
        Value::Function(_) => *out += "a function",
        other => *out += other.type_name(),
    }
}
