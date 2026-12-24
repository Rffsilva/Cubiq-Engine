//! One test per kind of problem, asserting the words an AI will read.

use super::*;

fn one(name: &str, src: &str) -> Vec<Problem> {
    check_with(
        &[Script {
            name: name.into(),
            source: src.into(),
        }],
        &Known::default(),
    )
}

fn world() -> Known {
    Known {
        world: Some("lvl".into()),
        entities: Some(vec![
            ("goal".into(), "trigger".into()),
            ("door".into(), "prop".into()),
            ("spawn".into(), "spawn".into()),
        ]),
        scripts: Some(vec!["main".into(), "util".into()]),
        cutscenes: Some(vec!["intro".into()]),
        effects: Some(vec!["sparks".into(), "smoke".into()]),
        flares: Some(vec!["boom".into()]),
        flare_sets: Some(vec!["ninja".into()]),
        sounds: Some(vec!["coin".into(), "beep".into()]),
        rigs: Some(vec!["player".into()]),
        prefabs: Some(vec!["tree".into()]),
    }
}

fn with_world(src: &str) -> Vec<Problem> {
    check_with(
        &[Script {
            name: "main".into(),
            source: src.into(),
        }],
        &world(),
    )
}

fn codes(p: &[Problem]) -> Vec<&str> {
    p.iter().map(|p| p.code.as_str()).collect()
}

#[test]
fn missing_end_points_at_the_opening_line() {
    let src = "game.on(\"tick\", function()\n  if x then\n    y = 1\nend)\n";
    let p = one("broken", src);
    assert_eq!(p.len(), 1, "{p:?}");
    let p = &p[0];
    assert_eq!((p.code.as_str(), p.line, p.col), ("syntax", Some(4), Some(4)), "{p:?}");
    assert!(p.message.contains("block inside this call is still open"), "{}", p.message);
    assert!(
        p.message.contains("(Luau: Expected identifier when parsing expression, got ')')"),
        "{}",
        p.message
    );
    let hint = p.hint.as_deref().unwrap();
    assert!(
        hint.starts_with("the `if` on line 2 seems to have no `end`: the `end` on line 4 lines up with the `function` on line 1"),
        "{hint}"
    );
    assert_eq!(p.snippet.as_deref(), Some("4 | end)\n  |    ^"));
    assert_eq!(p.text().lines().next().unwrap(), p.text(), "text() is one line");
    assert!(p.text().starts_with("scripts/broken.luau:4:4: error[syntax] "), "{}", p.text());
}

#[test]
fn unclosed_block_at_end_of_file() {
    let p = &one("s", "game.on(\"join\", function(p)\n  game.log(p)\n")[0];
    assert_eq!(p.code, "syntax");
    assert!(
        p.hint
            .as_deref()
            .unwrap()
            .contains("the `function` on line 1 is never closed: add `end`"),
        "{p:?}"
    );
}

#[test]
fn extra_end_is_called_out() {
    let src = "local function f()\n  if a then\n    b()\n  end\n  end\nend\n";
    let p = &one("s", src)[0];
    assert_eq!(p.line, Some(6));
    assert!(p.message.starts_with("this `end` has nothing to close"), "{}", p.message);
    assert!(
        p.hint
            .as_deref()
            .unwrap()
            .contains("the `end` on line 5 closes the `function` from line 1 but is indented deeper"),
        "{p:?}"
    );
}

#[test]
fn syntax_errors_in_plain_words() {
    let cases = [
        ("if a != b then end", "Luau writes 'not equal' as `~=`", Some(6)),
        ("local s = \"abc\nlocal t = 1", "this string is not closed", Some(11)),
        ("if x\n  y = 1\nend", "`then` is missing after the `if` condition", Some(3)),
        ("for i = 1, 3\n  x = i\nend", "`do` is missing after the `for` header", Some(3)),
        ("x == 1", "this line does nothing", Some(1)),
        ("local t = {a = 1 b = 2}", "table fields need a comma between them", None),
    ];
    for (src, want, col) in cases {
        let p = &one("s", src)[0];
        assert!(p.message.starts_with(want), "{src:?}: {}", p.message);
        if col.is_some() {
            assert_eq!(p.col, col, "{src:?}: {p:?}");
        }
        assert!(p.snippet.is_some(), "{src:?}");
    }
}

#[test]
fn unknown_game_function_suggests_the_real_one() {
    let p = one("main", "game.on(\"join\", function(p)\n  game.hdu(p, \"hi\")\nend)");
    assert_eq!(codes(&p), ["unknown-function"]);
    assert_eq!((p[0].line, p[0].col), (Some(2), Some(8)));
    assert_eq!(p[0].message, "game.hdu does not exist; did you mean game.hud?");
    assert_eq!(p[0].snippet.as_deref(), Some("2 |   game.hdu(p, \"hi\")\n  |        ^^^"));
    // Common names from other engines map to ours.
    let p = one("main", "game.destroy(1)\ngame.wait(1, print)");
    assert_eq!(p[0].message, "game.destroy does not exist; did you mean game.remove?");
    assert!(
        p[1].message.starts_with("game.wait does not exist; did you mean game.after"),
        "{}",
        p[1].message
    );
    // Not fooled by strings, comments or other tables' fields.
    assert!(one("m", "-- game.nope()\nlocal s = \"game.nope\"\nlocal t = {}\nt.game = 1\n").is_empty());
}

#[test]
fn colon_call_on_game() {
    let p = one("m", "game:log(\"x\")");
    assert_eq!(codes(&p), ["colon-call"]);
    assert_eq!(
        p[0].message,
        "game:log(...) passes `game` as the first argument; write game.log(...)"
    );
}

#[test]
fn argument_counts_and_literal_types() {
    let p = one("m", "game.tell(\"ana\", \"hi\")");
    assert_eq!(codes(&p), ["arg-type"]);
    assert_eq!(
        p[0].message,
        "game.tell: argument 1 (player) should be an entity id (a number), but it is the string \"ana\""
    );
    assert!(p[0].hint.as_deref().unwrap().contains("game.find(\"ana\")"));

    let p = one("m", "game.after(function() end)");
    assert_eq!(codes(&p), ["arg-count", "arg-type"]);
    assert_eq!(p[0].message, "game.after needs 2 arguments (game.after(seconds, fn)) but gets 1");
    assert_eq!(
        p[1].message,
        "game.after: argument 1 (seconds) should be a number, but it is a function"
    );

    let p = one("m", "game.hud(1, \"a\", \"b\")");
    assert_eq!((p[0].code.as_str(), p[0].severity.as_str()), ("arg-count", "warning"));
    assert!(p[0].message.starts_with("game.hud takes at most 2 arguments"), "{}", p[0].message);

    let p = one("m", "game.move(1, 5)");
    assert_eq!(
        p[0].message,
        "game.move: argument 2 (pos) should be a position like {x = 0, y = 1, z = 0}, but it is a number"
    );

    // Calls that expand, variables and numeric strings are not judged.
    assert!(
        one(
            "m",
            "local p = 1\ngame.tell(p, \"x\")\ngame.tell(table.unpack({1, \"x\"}))\ngame.hud(\"3\", 4)"
        )
        .is_empty()
    );
    // game.spawn without kind or pos; never a player.
    let p = one("m", "game.spawn{name = \"x\"}\ngame.spawn{kind = \"player\", pos = {0, 0, 0}}");
    assert_eq!(codes(&p), ["missing-field", "arg-type"]);
    assert_eq!(p[0].message, "game.spawn needs kind and pos in its table");
    assert_eq!(p[1].message, "game.spawn cannot make players (kind \"player\")");
}

#[test]
fn unknown_events_get_suggestions() {
    let p = one(
        "m",
        "game.on(\"jion\", function() end)\ngame.on(\"touch\", function() end)\ngame.on(\"start\", function() end)",
    );
    assert_eq!(codes(&p), ["unknown-event", "unknown-event", "unknown-event"]);
    assert_eq!(p[0].message, "unknown event 'jion'; did you mean 'join'?");
    assert_eq!((p[0].line, p[0].col), (Some(1), Some(9)));
    assert_eq!(p[1].message, "unknown event 'touch'; did you mean 'enter'?");
    assert!(p[2].hint.as_deref().unwrap().starts_with("code at the top of a script runs once"));
}

#[test]
fn names_missing_from_the_world_and_project() {
    let src = r#"
local d = game.find("dor")
game.on("enter", function(t, who, name)
  if name == "gaol" then game.cutscene(who, "intor") end
  if name == "goal" then game.effect("sprks", {0, 0, 0}) end
  game.sound("coyn", nil)
  game.rig(who, "playr")
end)
local npc = game.spawn{kind = "npc", name = "bob", pos = {0, 0, 0}, rig = "ninja", model = "tre", script = "guard"}
local b = game.find("bob")
local u = require("utl")
game.spawn{kind = "npc", pos = {0, 0, 0}, script = "kit/enemy"}
game.spawn{kind = "npc", pos = {0, 0, 0}, script = "kit/npc"}
"#;
    let p = with_world(src);
    let msgs: Vec<String> = p.iter().map(|p| format!("{} {}", p.code, p.message)).collect();
    let want = [
        "unknown-entity there is no entity 'dor' in world 'lvl'; did you mean 'door'?",
        "unknown-cutscene there is no cutscene 'intor'; did you mean 'intro'?",
        "unknown-effect there is no effect 'sprks'; did you mean 'sparks'?",
        "unknown-sound there is no sound 'coyn'; did you mean 'coin'?",
        "unknown-rig there is no rig 'playr'; did you mean 'player'?",
        "unknown-rig game.spawn: there is no rig 'ninja'",
        "unknown-prefab game.spawn: there is no prefab 'tre'; did you mean 'tree'?",
        "unknown-script game.spawn: there is no script 'guard'",
        "unknown-script require: there is no script 'utl' (scripts/utl.luau); did you mean 'util'?",
        "unknown-trigger there is no trigger named 'gaol' in world 'lvl'; did you mean 'goal'?",
    ];
    for w in want {
        assert!(msgs.iter().any(|m| m == w), "missing {w:?} in {msgs:#?}");
    }
    assert_eq!(p.len(), want.len(), "'bob' is spawned by a script, so found: {msgs:#?}");
    let trig = p.iter().find(|p| p.code == "unknown-trigger").unwrap();
    assert_eq!((trig.line, trig.col), (Some(4), Some(14)));
    assert!(trig.hint.as_deref().unwrap().starts_with("triggers with names: goal;"));
    // Without a world, names are not judged.
    assert!(one("m", "local d = game.find(\"dor\")").is_empty());
}

#[test]
fn globals_assigned_in_functions() {
    let src = r#"
count = 0
local total = 0
local function add(n)
  total += n
  count += 1
  score = n
  local mine = 1
  mine = 2
  for i = 1, 3 do i = i end
  local t = {field = 1}
  t.x = 2
  function helper() end
end
game.on("tick", function(dt)
  score = 2
  later = dt
end)
local later = 0
"#;
    let p = one("m", src);
    let msgs: Vec<String> = p
        .iter()
        .map(|p| format!("{}:{} {}", p.line.unwrap(), p.col.unwrap(), p.message))
        .collect();
    assert_eq!(
        msgs,
        [
            "7:3 `score` is assigned inside a function but never declared, so it becomes a global of this script; did you mean `local score`?",
            "13:12 `function helper` inside a function makes a global of this script; did you mean `local function helper`?",
            "17:3 `later` is declared with `local` further down (line 19), after this function, so here it is still a global of this script, not that local",
        ],
        "{p:#?}"
    );
    assert!(p.iter().all(|p| p.code == "global-in-function" && p.severity == "warning"));
    // Behaviours: methods with self, fields of the module table.
    let b = "local B = {}\nfunction B.init(self)\n  self.hits = 0\nend\nfunction B:tick(dt)\n  self.t = (self.t or 0) + dt\nend\nreturn B";
    assert!(one("b", b).is_empty(), "{:?}", one("b", b));
}

#[test]
fn suggestions() {
    assert_eq!(suggest("hdu", ["hud", "hurt", "tell"]), ["hud"]);
    assert_eq!(suggest("spwan", ["spawn", "sound"]), ["spawn"]);
    assert!(suggest("zzzzzz", ["spawn"]).is_empty());
    assert_eq!(distance("ab", "ba"), 1);
}

#[test]
fn the_lexer_survives_strings_and_comments() {
    let t = lex("local s = [[a\n]] .. 'b\\'c' --[==[ x\n ]==] x = `v{1}` 0x1F 1e-3");
    let kinds: Vec<Kind> = t.iter().map(|t| t.kind).collect();
    assert_eq!(
        kinds,
        [
            Kind::Keyword,
            Kind::Name,
            Kind::Op,
            Kind::Str,
            Kind::Op,
            Kind::Str,
            Kind::Name,
            Kind::Op,
            Kind::Interp,
            Kind::Num,
            Kind::Num
        ]
    );
    assert_eq!(t[3].value, "a\n");
    assert_eq!(t[5].value, "b'c");
    assert_eq!((t[6].line, t[6].col), (3, 7));
}
