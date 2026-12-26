//! Settings a tool does not have are refused, not ignored: a call with
//! `{"kind": "coin"}` to a tool without `kind` would otherwise do something
//! else than asked and say it went well. The call's arguments are held
//! against the tool's own input schema, at every depth, before it runs.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

/// What an object may hold: the union over the ways its schema allows.
#[derive(Default)]
struct Shape<'a> {
    fields: BTreeMap<&'a str, Vec<&'a Value>>,
    /// Schemas of the values of a table with free names.
    free: Vec<&'a Value>,
    items: Vec<&'a Value>,
    /// Anything goes.
    open: bool,
}

/// The first setting in `args` that `schema` (a tool's input schema) has
/// no place for, in words. None: all of them are known.
pub(crate) fn unknown_setting(schema: &Map<String, Value>, args: &Map<String, Value>) -> Option<String> {
    let root = Value::Object(schema.clone());
    // A tool without inputs has no `properties` at all.
    if !schema.contains_key("properties")
        && ["$ref", "allOf", "anyOf", "oneOf", "additionalProperties"]
            .iter()
            .all(|k| !schema.contains_key(*k))
    {
        return args
            .keys()
            .find(|k| !k.starts_with('_'))
            .map(|k| format!("unknown setting `{k}`: it takes none"));
    }
    look(&root, &[&root], &Value::Object(args.clone()), "", 0)
}

fn look(root: &Value, schemas: &[&Value], v: &Value, at: &str, depth: u32) -> Option<String> {
    if depth > 24 || !(v.is_object() || v.is_array()) {
        return None;
    }
    let mut shape = Shape::default();
    for s in schemas {
        gather(root, s, v, &mut shape, 0);
    }
    match v {
        Value::Object(o) => {
            // Not a place for an object at all: the tool says what it wants.
            if shape.fields.is_empty() && shape.free.is_empty() && !at.is_empty() {
                return None;
            }
            for (k, x) in o {
                let here = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
                let next = match shape.fields.get(k.as_str()) {
                    Some(f) => f,
                    None if !shape.free.is_empty() => &shape.free,
                    // Clients add `_meta` and the like.
                    None if shape.open || k.starts_with('_') => continue,
                    None => return Some(sentence(k, at, &shape)),
                };
                if let Some(e) = look(root, next, x, &here, depth + 1) {
                    return Some(e);
                }
            }
            None
        }
        Value::Array(a) => {
            if shape.items.is_empty() {
                return None;
            }
            a.iter()
                .enumerate()
                .find_map(|(i, x)| look(root, &shape.items, x, &format!("{at}[{i}]"), depth + 1))
        }
        _ => None,
    }
}

fn sentence(k: &str, at: &str, shape: &Shape) -> String {
    let whose = if at.is_empty() { String::new() } else { format!(" in {at}") };
    let names: Vec<&str> = shape.fields.keys().copied().collect();
    if names.is_empty() {
        return format!("unknown setting `{k}`{whose}: it takes none");
    }
    let near = names
        .iter()
        .map(|n| (steps(k, n), *n))
        .filter(|(d, n)| {
            *d <= 1 + k.len().min(n.len()) / 4
                || (k.len() >= 3 && n.len() >= 3 && (n.starts_with(k) || k.starts_with(n) || same_start(k, n) >= 4))
        })
        .min();
    let mean = near.map(|(_, n)| format!(", did you mean `{n}`?")).unwrap_or_default();
    format!("unknown setting `{k}`{whose}{mean} (it takes: {})", names.join(", "))
}

fn same_start(a: &str, b: &str) -> usize {
    a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count()
}

/// Letters to change, add or drop between two names.
fn steps(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let cost = corner + usize::from(x != *y);
            corner = row[j + 1];
            row[j + 1] = cost.min(row[j] + 1).min(corner + 1);
        }
    }
    row[b.len()]
}

fn gather<'a>(root: &'a Value, s: &'a Value, v: &Value, out: &mut Shape<'a>, depth: u32) {
    let Value::Object(o) = s else {
        // `true` (or anything odd) takes whatever comes.
        out.open |= s != &Value::Bool(false);
        return;
    };
    if depth > 16 {
        out.open = true;
        return;
    }
    let mut says = false;
    if let Some(r) = o.get("$ref").and_then(Value::as_str) {
        says = true;
        match r
            .strip_prefix('#')
            .and_then(|p| if p.is_empty() { Some(root) } else { root.pointer(p) })
        {
            Some(t) => gather(root, t, v, out, depth + 1),
            None => out.open = true,
        }
    }
    if let Some(all) = o.get("allOf").and_then(Value::as_array) {
        says = true;
        all.iter().for_each(|x| gather(root, x, v, out, depth + 1));
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(ways) = o.get(key).and_then(Value::as_array) {
            says = true;
            // `{"op": "stamp"}` picks its own way; if none fits, the
            // tool's own words about it are better than ours.
            let fit: Vec<&Value> = ways.iter().filter(|w| fits(root, w, v)).collect();
            out.open |= fit.is_empty();
            fit.into_iter().for_each(|w| gather(root, w, v, out, depth + 1));
        }
    }
    if let Some(p) = o.get("properties").and_then(Value::as_object) {
        says = true;
        for (k, x) in p {
            out.fields.entry(k).or_default().push(x);
        }
    }
    match o.get("additionalProperties") {
        Some(Value::Bool(true)) => out.open = true,
        Some(x @ Value::Object(_)) => {
            says = true;
            out.free.push(x);
        }
        Some(Value::Bool(false)) => says = true,
        _ => {}
    }
    if let Some(p) = o.get("patternProperties").and_then(Value::as_object) {
        says = true;
        out.free.extend(p.values());
    }
    match o.get("items") {
        Some(Value::Array(a)) => out.items.extend(a),
        Some(x) => out.items.push(x),
        None => {}
    }
    if let Some(a) = o.get("prefixItems").and_then(Value::as_array) {
        out.items.extend(a);
    }
    // An object nothing is said about.
    out.open |= !says && of_type(o, "object").unwrap_or(true);
}

/// Does its `type` name `t`? None: it has no type.
fn of_type(o: &Map<String, Value>, t: &str) -> Option<bool> {
    Some(match o.get("type")? {
        Value::String(s) => s == t,
        Value::Array(a) => a.iter().any(|x| x == t),
        _ => true,
    })
}

/// Could `v` be meant for this way? Only what rules it out for certain
/// counts: another type, or a tag (`kind`, `op`) with another value.
fn fits(root: &Value, way: &Value, v: &Value) -> bool {
    let Value::Object(o) = way else { return true };
    if let Some(t) = o
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|r| root.pointer(r.strip_prefix('#')?))
    {
        return fits(root, t, v);
    }
    let kind = if v.is_array() { "array" } else { "object" };
    if of_type(o, kind) == Some(false) {
        return false;
    }
    let Some(p) = o.get("properties").and_then(Value::as_object) else {
        return true;
    };
    p.iter().all(|(k, s)| match (s.get("const"), v.get(k)) {
        (Some(want), Some(got)) => want == got,
        _ => true,
    })
}

#[cfg(test)]
mod tests {
    use schemars::JsonSchema;
    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    #[allow(dead_code)]
    #[derive(Deserialize, JsonSchema)]
    struct Args {
        name: String,
        clip: Option<Clip>,
        ops: Vec<Op>,
        values: BTreeMap<String, Value>,
        rows: BTreeMap<String, Clip>,
        any: Option<Value>,
    }

    #[allow(dead_code)]
    #[derive(Deserialize, JsonSchema)]
    struct Clip {
        length: f64,
        looping: bool,
        next: Option<Box<Clip>>,
    }

    #[allow(dead_code)]
    #[derive(Deserialize, JsonSchema)]
    #[serde(tag = "op", rename_all = "snake_case")]
    enum Op {
        Stamp { prefab: String },
        Fill { material: String, shape: Shape2 },
    }

    #[allow(dead_code)]
    #[derive(Deserialize, JsonSchema)]
    #[serde(rename_all = "snake_case")]
    enum Shape2 {
        Ball { r: f64 },
        Everything,
    }

    fn says(v: Value) -> Option<String> {
        let s = schemars::schema_for!(Args);
        unknown_setting(s.as_object().unwrap(), v.as_object().unwrap())
    }

    #[test]
    fn unknown_settings_are_found_at_every_depth() {
        for good in [
            json!({"name": "a", "clip": {"length": 1, "next": {"looping": true}}, "_meta": {"x": 1}}),
            json!({"clip": null, "values": {"free": {"as": "you like"}}, "any": {"a": [{"b": 1}]}}),
            json!({"ops": [{"op": "stamp", "prefab": "x"}, {"op": "fill", "material": "m", "shape": {"ball": {"r": 1}}}, {"op": "fill", "shape": "everything"}]}),
            // Wrong in ways the tool itself explains.
            json!({"ops": [{"op": "nope", "what": 1}], "clip": 3}),
        ] {
            assert_eq!(says(good.clone()), None, "{good}");
        }
        for (bad, has) in [
            (json!({"nmae": "a"}), "unknown setting `nmae`, did you mean `name`?"),
            (json!({"clip": {"loop": true}}), "`loop` in clip, did you mean `looping`?"),
            (
                json!({"clip": {"next": {"keys": 1}}}),
                "`keys` in clip.next (it takes: length, looping, next)",
            ),
            (json!({"rows": {"walk": {"len": 1}}}), "`len` in rows.walk"),
            (
                json!({"ops": [{"op": "stamp", "material": "m"}]}),
                "`material` in ops[0] (it takes: op, prefab)",
            ),
            (
                json!({"ops": [{"op": "fill", "shape": {"ball": {"radius": 2}}}]}),
                "`radius` in ops[0].shape.ball",
            ),
        ] {
            let e = says(bad.clone()).unwrap_or_else(|| panic!("{bad} passed"));
            assert!(e.contains(has), "{e}");
        }
        let none = json!({"type": "object"});
        let e = unknown_setting(none.as_object().unwrap(), json!({"kind": "x"}).as_object().unwrap());
        assert!(e.unwrap().contains("takes none"));
    }
}
