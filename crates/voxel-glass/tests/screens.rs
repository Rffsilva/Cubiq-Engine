//! Every look and ready screen reads, draws and is easy to use; clicks,
//! keys, pages and values do what the language says.

use std::sync::{Arc, OnceLock};

use serde_json::{Value, json};
use voxel_glass::*;

fn fonts() -> Arc<Fonts> {
    static F: OnceLock<Arc<Fonts>> = OnceLock::new();
    F.get_or_init(|| Arc::new(Fonts::new(vec![], vec![]))).clone()
}

fn read(text: &str) -> Glass {
    parse(text, &builtin_look).unwrap_or_else(|e| panic!("{e}\n{text}"))
}

fn stage(g: &Glass) -> Stage {
    let mut s = Stage::new(fonts());
    s.draw(g, &g.preview, &View::still(1920.0, 1080.0));
    s
}

#[test]
fn looks_read() {
    for (n, t) in LOOKS {
        let l = parse_look(t, &builtin_look).unwrap_or_else(|e| panic!("{n}: {e}"));
        assert_eq!(l.name, *n);
        assert!(!about(t).is_empty(), "{n} says nothing about itself");
    }
}

#[test]
fn ready_screens_are_good() {
    let mut bad = vec![];
    for (n, t) in SCREENS {
        let g = read(t);
        assert_eq!(g.name, *n);
        for x in check(&g, &fonts(), &g.preview) {
            bad.push(format!("{n} {}: line {} {}: {}", x.level, x.line, x.page, x.what));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn every_screen_works_in_every_look() {
    let all: Vec<(&str, &str, &str)> = SCREENS
        .iter()
        .flat_map(|(n, t)| LOOKS.iter().map(move |(l, _)| (*n, *t, *l)))
        .collect();
    let one = |(n, t, l): &(&str, &str, &str)| {
        let lines = t.lines().map(|x| {
            if x.starts_with("look ") {
                format!("look {l}")
            } else {
                x.to_string()
            }
        });
        let g = read(&lines.collect::<Vec<_>>().join("\n"));
        let notes = check(&g, &fonts(), &g.preview);
        let bad = notes.iter().filter(|x| x.level == "bad");
        bad.map(|x| format!("{n} in {l}: line {} {}: {}", x.line, x.page, x.what))
            .collect::<Vec<_>>()
    };
    let bad: Vec<String> = std::thread::scope(|s| {
        let parts: Vec<_> = all
            .chunks(all.len().div_ceil(4))
            .map(|c| s.spawn(move || c.iter().flat_map(one).collect::<Vec<_>>()))
            .collect();
        parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
    });
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

const MENU: &str = r#"glass m "t"
menu
preview list=[{"n":"a"},{"n":"b"}] tab="one" loud=50 on=false size="Low" gold=5
page main
  col at=center w=600
    button go_on "Go on" first
    button "More" go=more
    button item each=list "{it.n}"
    tab "Two" set=tab:two
    text "second" if=tab=two
    slider loud "Loud" value=loud step=10
    toggle on "On" value=on
    choice size "Size" value=size options=Low|High
    button dear "Dear" off=gold<10
page more
  button back "Back" at=center go=back key="Esc" first
"#;

#[test]
fn clicks_and_keys() {
    let g = read(MENU);
    let mut s = stage(&g);
    let v = &g.preview;
    let show = View::still(1920.0, 1080.0);
    assert_eq!(s.focus.as_deref(), Some("go_on"));
    assert_eq!(s.click(&g, v, "item.2", None), [Deed::Click("item.2".into())]);
    assert!(s.click(&g, v, "dear", None).is_empty(), "it is switched off");
    assert_eq!(s.click(&g, v, "loud", None), [Deed::Change("loud".into(), json!(60.0))]);
    assert_eq!(s.click(&g, v, "on", None), [Deed::Change("on".into(), json!(true))]);
    assert_eq!(s.click(&g, v, "size", None), [Deed::Change("size".into(), json!("High"))]);
    let tab = s.hits.iter().find(|h| h.text == "Two").unwrap().id.clone();
    s.click(&g, v, &tab, None);
    s.draw(&g, v, &show);
    assert!(s.hits.iter().any(|h| h.text == "second"));
    // Down through all of them and round again.
    s.focus = Some("go_on".into());
    for want in ["item.1", "item.2"] {
        s.go(&g, v, Way::Down);
        if want == "item.1" {
            s.go(&g, v, Way::Down);
        }
        assert_eq!(s.focus.as_deref(), Some(want));
    }
    s.focus = Some("loud".into());
    assert_eq!(s.go(&g, v, Way::Left), [Deed::Change("loud".into(), json!(50.0))]);
    // Pages, and back by a key.
    let more = s.hits.iter().find(|h| h.text == "More").unwrap().id.clone();
    s.click(&g, v, &more, None);
    s.draw(&g, v, &show);
    assert!(s.deep() && s.hits.iter().all(|h| h.id != "go_on"));
    let back = s.key("esc").unwrap().id.clone();
    s.click(&g, v, &back, None);
    s.draw(&g, v, &show);
    assert!(!s.deep() && s.hits.iter().any(|h| h.id == "go_on"));
    // The same without a window.
    let mut own = Values::new();
    click(&g, &fonts(), v, &mut own, &more);
    assert_eq!(own.get("page"), Some(&Value::from("more")));
    click(&g, &fonts(), v, &mut own, "back");
    assert_eq!(own.get("page"), Some(&Value::from("main")));
}

#[test]
fn moves_and_settles() {
    let g = read("glass m\nhud\npreview hp=100\ncol at=center enter=rise,0.3\n  bar hp value=hp react=hp,shake\n  text \"hello\"\n");
    let mut s = Stage::new(fonts());
    let mut v = View::still(1920.0, 1080.0);
    v.still = false;
    let mut values = g.preview.clone();
    v.time = 1.0;
    let a = s.draw(&g, &values, &v);
    assert!(a.iter().all(|p| p.more[0] < 0.01), "it is not there yet");
    let mut last = vec![];
    for i in 1..60 {
        v.time = 1.0 + i as f64 / 60.0;
        last = s.draw(&g, &values, &v);
    }
    assert!(last.iter().all(|p| p.more[0] > 0.99));
    let full = s.hits.iter().find(|h| h.id == "hp").unwrap().fill;
    assert_eq!(full, 1.0);
    values.insert("hp".into(), json!(40));
    s.draw(&g, &values, &v);
    v.time += 0.02;
    let hit = s.draw(&g, &values, &v);
    assert_ne!(hit[0].at, last[0].at, "it shakes");
    for _ in 0..240 {
        v.time += 1.0 / 60.0;
        last = s.draw(&g, &values, &v);
    }
    assert!((s.hits.iter().find(|h| h.id == "hp").unwrap().fill - 0.4).abs() < 0.001);
    assert_eq!(s.draw(&g, &values, &v), last, "it rests");
}

#[test]
fn faults_say_where_and_what() {
    for (t, line, part) in [
        ("glass a\nbuton x \"y\"", 2, "did you mean 'button'"),
        ("glass a\ntext \"x\" colour=red", 2, "colour"),
        ("glass a\ntext \"x\" color=redd", 2, "redd"),
        ("glass a\nlook embr", 2, "did you mean 'ember'"),
        ("glass a\nicon hart", 2, "did you mean 'heart'"),
        ("glass a\nbutton \"x\" go=nowhere", 2, "nowhere"),
        ("glass a\ntext \"never closed", 2, "closed"),
        ("", 1, "empty"),
    ] {
        let e = parse(t, &builtin_look).expect_err(t);
        assert_eq!(e.line, line, "{t}: {e}");
        assert!(e.to_string().contains(part), "{t}: {e}");
    }
}

#[test]
fn check_finds_what_is_wrong() {
    let bad = |t: &str| {
        let g = read(t);
        check(&g, &fonts(), &g.preview)
            .iter()
            .map(|n| n.what.clone())
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert!(bad("glass a\nhud\ntext \"tiny\" at=top size=12").contains("too small"));
    assert!(bad("glass a\nhud\ntext \"pale\" at=top color=#808080 drop=none").contains("hard to read"));
    assert!(bad("glass a\nhud\ntext \"one here\" at=top\ntext \"two here\" at=top").contains("lies over"));
    assert!(bad("glass a\nhud\npanel w=1200 h=700 at=center").contains("middle"));
    assert!(bad("glass a\nhud\ntext \"away\" at=top_right x=300").contains("runs off"));
}

#[test]
fn tabs_start_on_the_first_and_turn() {
    let g = read(
        "glass t \"t\"\nmenu\nrow at=center\n  tab \"One\" set=tab:one\n  tab \"Two\" set=tab:two\n  button a \"A\" if=tab=one\n  button b \"B\" if=tab=two\n",
    );
    let mut s = Stage::new(fonts());
    let view = View::still(1920.0, 1080.0);
    // The game never said which tab is open.
    let none = Default::default();
    let has = |s: &Stage, id: &str| s.hits.iter().any(|h| h.id == id);
    s.draw(&g, &none, &view);
    assert!(has(&s, "a") && !has(&s, "b"));
    s.click(&g, &none, "two", None);
    s.draw(&g, &none, &view);
    assert!(has(&s, "b") && !has(&s, "a"));
}

/// `x` and `y` can follow a value: marks on a map, lines on a bar.
#[test]
fn places_follow_values() {
    let g = read("glass map \"Marks\"\nhud\nstack at=center w=200 h=200\n  icon skull each=near at=center x={it.x} y={it.y} icon_size=20");
    let places = |x: f64| {
        let mut s = Stage::new(fonts());
        let values = [("near".to_string(), json!([{"x": x, "y": -30}, {"x": 0, "y": 0}]))].into();
        s.draw(&g, &values, &View::still(1920.0, 1080.0))
    };
    let (a, b) = (format!("{:?}", places(0.0)), format!("{:?}", places(40.0)));
    assert_ne!(a, b, "the mark did not move with its value");
    assert!(parse("glass a \"b\"\nhud\ntext \"c\" at=top x=far", &builtin_look).is_err());
}

/// A tall child of a growing box takes the box's share, not the whole column.
#[test]
fn growing_boxes_leave_room_for_what_follows() {
    let g = read(
        "glass a \"b\"\nmenu\ncol at=center w=300 h=400\n  stack grow=1\n    shape w=full h=full fill=accent\n  button go \"Go\" h=60",
    );
    let mut s = stage(&g);
    s.draw(&g, &g.preview, &View::still(1920.0, 1080.0));
    let b = s.hits.iter().find(|x| x.id == "go").expect("the button");
    assert!(b.rect[1] + b.rect[3] <= 540.0 + 200.5, "the button is pushed out: {:?}", b.rect);
}

#[test]
fn an_id_may_stand_twice_when_only_one_shows() {
    let t =
        "glass a \"\"\npreview saved=true\nmenu\ncol at=center\n  button play \"Continue\" if=saved\n  button play \"Play\" if=!saved\n";
    let g = read(t);
    let s = stage(&g);
    assert_eq!(
        s.hits
            .iter()
            .filter(|h| h.id == "play")
            .map(|h| h.text.as_str())
            .collect::<Vec<_>>(),
        ["Continue"]
    );
    // Both shown is found by the check; no `if` is refused at once.
    let both = read(&t.replace("if=!saved", "if=saved|!saved"));
    assert!(check(&both, &fonts(), &both.preview).iter().any(|n| n.what.contains("same id")));
    let e = parse(&t.replace(" if=!saved", ""), &builtin_look).unwrap_err().to_string();
    assert!(e.contains("already used on line 5") && e.contains("if="), "{e}");
    // Each page may have its own.
    read("glass a \"\"\nmenu\npage one\n  button close \"Back\" go=two\npage two\n  button close \"Back\"\n");
}

#[test]
fn widths_follow_values_and_squeezed_words_are_told() {
    let g = read(
        "glass a \"\"\npreview wide=300 life=5 share=50\ncol at=center w=400\n  bar value=life max=10 w={wide}\n  panel mine w={share}%\n    text \"x\"\n",
    );
    let mut s = stage(&g);
    let wide = |s: &Stage| {
        s.hits
            .iter()
            .filter(|h| h.what == What::Bar || h.id == "mine")
            .map(|h| h.rect[2].round())
            .collect::<Vec<_>>()
    };
    assert_eq!(wide(&s), [300.0, 200.0]);
    let mut v = g.preview.clone();
    v.insert("wide".into(), json!(120));
    v.remove("share");
    s.draw(&g, &v, &View::still(1920.0, 1080.0));
    assert_eq!(wide(&s)[0], 120.0);
    assert!(g.values().contains(&"wide".to_string()));

    let g = read("glass a \"\"\nmenu\nrow at=center w=300 gap=8\n  button one \"Travel onwards\" w=60\n  button two \"{label}\" grow=1\n");
    let said: Vec<String> = check(&g, &fonts(), &g.preview).into_iter().map(|n| n.what).collect();
    assert!(
        said.iter().any(|s| s.contains("Travel onwards") && s.contains("smaller to fit")),
        "{said:#?}"
    );
    assert!(!said.iter().any(|s| s.contains("only a picture")), "{said:#?}");
}

#[test]
fn a_colour_on_an_icon_beats_the_looks_colour_for_icons() {
    // In this look icons are drawn in a colour of their own.
    let drawn = |how: &str| {
        let g = read(&format!("glass a \"a star\"\nlook blocks\npage main\n  icon star size=70 {how}\n"));
        let mut s = Stage::new(fonts());
        format!("{:?}", s.draw(&g, &g.preview, &View::still(1920.0, 1080.0)))
    };
    assert_eq!(drawn("color=#00ff00"), drawn("icon_color=#00ff00"));
    assert_ne!(drawn("color=#00ff00"), drawn(""));
}

/// "Play again" on a HUD needs the mouse, the rest of the round does not.
#[test]
fn a_hud_takes_the_mouse_while_its_first_button_shows() {
    let text =
        "glass h \"x\"\nlook plain\nhud\nbutton map \"Map\" key=\"M\" at=top\nbutton again \"Play again\" at=center first if=ended\n";
    let g = voxel_glass::parse(text, &voxel_glass::builtin_look).unwrap();
    let fonts = std::sync::Arc::new(voxel_glass::Fonts::new(vec![], vec![]));
    let own = voxel_glass::Values::new();
    let mut v = voxel_glass::Values::new();
    assert!(!voxel_glass::takes_mouse(&g, &fonts, &v, &own));
    v.insert("ended".into(), true.into());
    assert!(voxel_glass::takes_mouse(&g, &fonts, &v, &own));
    let mut focus = None;
    let deeds = voxel_glass::steer(&g, &fonts, &v, &mut own.clone(), &mut focus, voxel_glass::Steer::Select).unwrap();
    assert_eq!(deeds, [voxel_glass::Deed::Click("again".into())]);
}

/// Dev team issue #316: the stack a player carries hangs on the mouse.
#[test]
fn a_carried_stack_hangs_on_the_pointer() {
    let text = "glass bag \"x\"\nlook plain\nmenu\npanel at=center\n  row gap=20\n    slot a value=a w=100 h=100 click first\n    slot held value=held w=74 h=74 follow\n    slot b value=b w=100 h=100 click\n";
    let g = read(text);
    let mut s = stage(&g);
    let mut v = Values::new();
    v.insert("a".into(), json!({"icon": "sword"}));
    let mut view = View::still(1920.0, 1080.0);
    (view.still, view.pointer) = (false, Some([300.0, 200.0]));
    let find = |s: &Stage, id: &str| s.hits.iter().find(|h| h.id == id).cloned();
    s.draw(&g, &v, &view);
    assert!(find(&s, "held").is_none(), "nothing is carried");
    let room = find(&s, "b").unwrap().rect;
    let empty = s.draw(&g, &v, &view).len();

    v.insert("held".into(), json!({"icon": "axe", "count": 3}));
    assert!(s.draw(&g, &v, &view).len() > empty, "it is drawn");
    let h = find(&s, "held").unwrap();
    assert_eq!(h.rect, [263.0, 163.0, 74.0, 74.0]);
    assert_eq!(s.hits.last().unwrap().id, "held", "above everything");
    assert_eq!(find(&s, "b").unwrap().rect, room, "it takes no room");
    // Over a slot, clicks go through to it.
    let to = [room[0] + 50.0, room[1] + 50.0];
    view.pointer = Some(to);
    s.draw(&g, &v, &view);
    assert_eq!(s.at(to).unwrap().id, "b");
    // A controller has no pointer: it hangs on what has the focus.
    let mut s = stage(&g);
    s.draw(&g, &v, &View::still(1920.0, 1080.0));
    let (h, a) = (find(&s, "held").unwrap().rect, find(&s, "a").unwrap().rect);
    assert!(
        h[0] > a[0] && h[0] < a[0] + a[2] && h[1] > a[1] && h[1] < a[1] + a[3],
        "{h:?} {a:?}"
    );
    let notes = check(&g, &fonts(), &v);
    assert!(notes.iter().all(|n| n.level != "bad"), "{notes:?}");
}

#[test]
fn long_lists_and_canvases() {
    let g = read("glass a\ncol\n  text \"{it}\" each=names\n  canvas map w=200 h=200");
    let names: Vec<Value> = (0..250).map(|i| json!(format!("n{i}"))).collect();
    let values: Values = [("names".to_string(), Value::Array(names))].into_iter().collect();
    let notes = check(&g, &fonts(), &values);
    assert!(
        notes
            .iter()
            .any(|n| n.level == "bad" && n.what.contains("250 entries and only the first 200")),
        "{notes:?}"
    );
    // The canvas is a picture called "canvas:map", sharp cells stay crisp.
    let mut s = Stage::new(fonts());
    s.draw(&g, &values, &View::still(800.0, 600.0));
    assert!(s.pictures.wanted.iter().any(|w| w == "canvas:map"), "{:?}", s.pictures.wanted);
    let red = Picture {
        width: 4,
        height: 4,
        rgba: [255, 0, 0, 255].repeat(16),
    };
    s.pictures.put("canvas:map", Some(&red));
    let v = s.pictures.version;
    let blue = Picture {
        width: 4,
        height: 4,
        rgba: [0, 0, 255, 255].repeat(16),
    };
    s.pictures.put("canvas:map", Some(&blue));
    assert_eq!(s.pictures.version, v + 1);
    assert_eq!(&s.pictures.sheet.rgba[..4], &[0, 0, 255, 255], "painted over in its place");
    assert!(parse("glass a\ncanvas", &builtin_look).is_err());
}

/// A box shrinks to its longest line; that must not break the lines again.
#[test]
fn a_box_keeps_the_lines_it_was_made_for() {
    let mut bad = Vec::new();
    let mut seen = 0;
    for look in ["plain", "ember", "parchment"] {
        for (at, icon) in [("top_left", 26), ("center", 21), ("bottom_right", 0)] {
            for max in (200..460).step_by(7) {
                let icon = if icon > 0 {
                    format!("  icon flag-banner icon_size={icon}\n")
                } else {
                    String::new()
                };
                let g = read(&format!(
                    "glass a \"x\"\nlook {look}\nhud\nmargin 18\nstyle plate pad=14,8 line=2,edge/50\nplate p at={at} gap=12 across=middle\n{icon}  text words \"The oath: Beat five creatures: they come at night, in caves and in ruins\" size=22 max_w={max}\n"
                ));
                let mut s = stage(&g);
                s.draw(&g, &Values::new(), &View::still(1920.0, 1080.0));
                let find = |id: &str| s.hits.iter().find(|h| h.id == id).unwrap();
                let (p, w) = (find("p"), find("words"));
                seen += 1;
                if w.lines as f32 * w.font * 1.25 > p.rect[3] - 16.0 + 0.5 {
                    bad.push((look, at, max));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} of {seen}: {:?}", bad.len(), &bad[..bad.len().min(9)]);
}
