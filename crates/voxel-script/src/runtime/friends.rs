//! Playing together, for scripts: letting others into the running game
//! (`game.host`, `game.hosting`, `game.stop_hosting`), sending a player to
//! another game and back (`game.join`, `game.leave`), and the built-in
//! screen for both (`game.play_together`).

use std::cell::RefCell;

use mlua::{Function, Lua, Table, Value};
use voxel_net::core::{CoreAccess, LogLine};
use voxel_net::host::{Invite, WORDS, read_address};
use voxel_sim::EntityId;

use super::{ScriptRules, rt_err};

fn invite_table(lua: &Lua, i: &Invite) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.raw_set("address", i.address.as_str())?;
    t.raw_set("port", i.port)?;
    t.raw_set("key", i.key.as_str())?;
    Ok(t)
}

fn text(what: &str, v: &Value, max: usize) -> mlua::Result<String> {
    match v {
        Value::String(s) => {
            let s = s.to_str()?.trim().to_string();
            if s.is_empty() || s.len() > max || s.chars().any(char::is_control) {
                return Err(rt_err(format!("{what} must be 1 to {max} printable characters")));
            }
            Ok(s)
        }
        _ => Err(rt_err(format!("{what} must be a text"))),
    }
}

pub(super) fn bind<'s, 'a: 's, 'b, 'c>(
    scope: &'s mlua::Scope<'s, '_>,
    this: &'a ScriptRules,
    ac: &'a RefCell<&'b mut CoreAccess<'c>>,
) -> mlua::Result<()> {
    let set = |name: &str, f: Function| this.core.raw_set(name, f);
    set(
        "host",
        scope.create_function(move |lua, opts: Option<Table>| {
            const W: &str = "game.host";
            let (mut port, mut key) = (None, None);
            if let Some(t) = opts {
                for pair in t.pairs::<String, Value>() {
                    let (k, v) = pair?;
                    match k.as_str() {
                        "port" => {
                            let n = match v {
                                Value::Integer(n) => n as f64,
                                Value::Number(n) => n,
                                _ => 0.0,
                            };
                            if n.fract() != 0.0 || !(1.0..=65535.0).contains(&n) {
                                return Err(rt_err(format!("{W}: port must be a whole number, 1 to 65535")));
                            }
                            port = Some(n as u16);
                        }
                        "key" => key = Some(text("game.host: key", &v, 128)?),
                        _ => return Err(rt_err(format!("{W}: unknown setting '{k}'; settings are port and key"))),
                    }
                }
            }
            let mut a = ac.borrow_mut();
            let opened = match a.host.as_mut() {
                Some(h) => h.open(port, key),
                None => Err("this game has no network".into()),
            };
            match opened {
                Ok(i) => {
                    a.log.push(LogLine::Info(format!("open to others at {}", i.address)));
                    Ok((Value::Table(invite_table(lua, &i)?), None))
                }
                Err(e) => {
                    a.log.push(LogLine::Info(format!("{W}: {e}")));
                    Ok((Value::Nil, Some(e)))
                }
            }
        })?,
    )?;
    set(
        "hosting",
        scope.create_function(move |lua, ()| {
            let a = ac.borrow();
            let i = a.host.as_ref().and_then(|h| h.invite());
            i.map(|i| invite_table(lua, &i)).transpose()
        })?,
    )?;
    set(
        "stop_hosting",
        scope.create_function(move |_, ()| Ok(ac.borrow_mut().host.as_mut().is_some_and(|h| h.close())))?,
    )?;
    set(
        "join",
        scope.create_function(move |_, (player, address, key): (u32, Value, Option<String>)| {
            let address = text("game.join: address", &address, 512)?;
            let (address, pasted) = read_address(&address);
            let key = key.or(pasted).unwrap_or_default().trim().to_string();
            let mut a = ac.borrow_mut();
            let Some(name) = a.clients.values().find(|c| c.entity == EntityId(player)).map(|c| c.name.clone()) else {
                return Err(rt_err(format!("game.join: {player} is not a player")));
            };
            a.log.push(LogLine::Info(format!("{name} goes to the game at {address}")));
            a.first_person(Some(EntityId(player)), |f| {
                f.travel.count += 1;
                f.travel.to = Some((address.clone(), key.clone()));
            });
            Ok(())
        })?,
    )?;
    set(
        "leave",
        scope.create_function(move |_, player: Option<u32>| {
            ac.borrow_mut().first_person(player.map(EntityId), |f| {
                f.travel.count += 1;
                f.travel.to = None;
            });
            Ok(())
        })?,
    )?;
    set(
        "play_together",
        scope.create_function(move |_, (player, opts): (Option<u32>, Option<Table>)| {
            const W: &str = "game.play_together";
            let mut t = voxel_net::host::Together::default();
            for pair in opts.iter().flat_map(|o| o.pairs::<String, Value>()) {
                let (k, v) = pair?;
                match (k.as_str(), v) {
                    ("host", Value::Boolean(b)) => t.no_host = !b,
                    ("join", Value::Boolean(b)) => t.no_join = !b,
                    ("host" | "join", _) => return Err(rt_err(format!("{W}: {k} must be true or false"))),
                    ("words", Value::Table(w)) => {
                        for pair in w.pairs::<String, Value>() {
                            let (k, v) = pair?;
                            if !WORDS.iter().any(|w| w.0 == k) {
                                let all: Vec<&str> = WORDS.iter().map(|w| w.0).collect();
                                return Err(rt_err(format!("{W}: no word '{k}'; words are {}", all.join(", "))));
                            }
                            t.words.insert(k.clone(), text(&format!("{W}: the word '{k}'"), &v, 200)?);
                        }
                    }
                    ("words", _) => return Err(rt_err(format!("{W}: words must be a table of texts"))),
                    _ => return Err(rt_err(format!("{W}: unknown setting '{k}'; settings are host, join and words"))),
                }
            }
            if t.no_host && t.no_join {
                return Err(rt_err(format!("{W}: with host and join both false there is nothing to show")));
            }
            let mut a = ac.borrow_mut();
            a.log.push(LogLine::Info("opened the Play together screen".into()));
            a.first_person(player.map(EntityId), |f| {
                let count = f.together.count + 1;
                f.together = voxel_net::host::Together { count, ..t.clone() };
            });
            Ok(())
        })?,
    )?;
    Ok(())
}
