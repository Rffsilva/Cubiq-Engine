//! Real game controllers. Each system has its own way to read them:
//! Apple's GameController framework on a Mac (it knows Xbox, PlayStation
//! and Switch controllers by itself), gilrs on Windows, and the kernel's
//! input devices on Linux (no library needed, so servers do not need one
//! either). All give the same [`PadState`]; what a button does is decided
//! in `voxel_net::pad`.

use voxel_net::pad::{Device, PadState};

/// One controller now.
#[derive(Clone, Debug)]
pub struct Pad {
    /// Stays the same while it is connected.
    pub id: u64,
    pub name: String,
    pub device: Device,
    pub state: PadState,
}

/// The controllers of this computer.
#[derive(Default)]
pub struct Pads {
    system: Option<system::System>,
    failed: bool,
    /// The one used last, and how every one was held last time.
    used: Option<u64>,
    last: std::collections::HashMap<u64, PadState>,
}

impl Pads {
    /// Every controller connected, as it is held now. The first call
    /// starts listening.
    pub fn all(&mut self) -> Vec<Pad> {
        if self.failed {
            return Vec::new();
        }
        if self.system.is_none() {
            match system::System::new() {
                Ok(s) => self.system = Some(s),
                Err(e) => {
                    log::warn!("game controllers cannot be read: {e}");
                    self.failed = true;
                    return Vec::new();
                }
            }
        }
        self.system.as_mut().map(|s| s.read()).unwrap_or_default()
    }

    /// The controller the player uses: the one touched last.
    pub fn used(&mut self) -> Option<Pad> {
        let all = self.all();
        self.pick(all)
    }

    fn pick(&mut self, mut all: Vec<Pad>) -> Option<Pad> {
        for p in &all {
            let moved = self.last.get(&p.id) != Some(&p.state);
            if moved && !p.state.idle() {
                self.used = Some(p.id);
            }
        }
        self.last = all.iter().map(|p| (p.id, p.state.clone())).collect();
        let i = all.iter().position(|p| Some(p.id) == self.used)?;
        Some(all.swap_remove(i))
    }
}

/// `cubiq pads`: which controllers this computer has and what is pressed
/// on them, in words.
pub fn watch(seconds: f64) -> i32 {
    let mut pads = Pads::default();
    let start = std::time::Instant::now();
    let mut names = Vec::new();
    let mut said = String::new();
    loop {
        let all = pads.all();
        if pads.failed {
            eprintln!("game controllers cannot be read on this computer");
            return 1;
        }
        let now: Vec<String> = all.iter().map(|p| format!("{} ({})", p.name, p.device.name())).collect();
        if now != names {
            names = now;
            println!("controllers: {}", if names.is_empty() { "none".into() } else { names.join(", ") });
        }
        for p in all.iter().filter(|p| !p.state.idle()) {
            let s = &p.state;
            let down: Vec<&str> = s.down.iter().copied().collect();
            let line = format!(
                "{}: [{}] left stick {:.1} {:.1}, right stick {:.1} {:.1}, triggers {:.1} {:.1}",
                p.name,
                down.join(" "),
                s.left[0],
                s.left[1],
                s.right[0],
                s.right[1],
                s.triggers[0],
                s.triggers[1]
            );
            if line != said {
                println!("{line}");
                said = line;
            }
        }
        if start.elapsed().as_secs_f64() >= seconds {
            if names.is_empty() {
                println!("controllers: none");
            }
            return 0;
        }
        system::wait(0.03);
    }
}

#[cfg(target_os = "macos")]
mod system {
    use objc2::rc::Retained;
    use objc2_foundation::{NSDate, NSRunLoop};
    use objc2_game_controller::{GCController, GCControllerButtonInput, GCControllerDirectionPad, GCDevice};
    use voxel_net::pad::{Device, PadState};

    use super::Pad;

    pub struct System;

    /// Let news of controllers come in (a window's own loop does it).
    pub fn wait(seconds: f64) {
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds));
    }

    fn stick(s: Retained<GCControllerDirectionPad>) -> [f64; 2] {
        // SAFETY: plain property reads on the main thread.
        unsafe { [s.xAxis().value() as f64, s.yAxis().value() as f64] }
    }

    impl System {
        pub fn new() -> Result<Self, String> {
            // The game decides itself when it listens (its window in front).
            // SAFETY: a plain property.
            unsafe { GCController::setShouldMonitorBackgroundEvents(true) };
            Ok(Self)
        }

        pub fn read(&mut self) -> Vec<Pad> {
            // SAFETY: plain property reads on the main thread, where the
            // framework changes them too.
            unsafe { GCController::controllers() }.iter().filter_map(|c| pad(&c)).collect()
        }
    }

    fn pad(c: &GCController) -> Option<Pad> {
        // SAFETY: as in `read`.
        unsafe {
            let g = c.extendedGamepad()?;
            let kind = c.productCategory().to_string();
            let d = g.dpad();
            let mut state = PadState {
                left: stick(g.leftThumbstick()),
                right: stick(g.rightThumbstick()),
                triggers: [g.leftTrigger().value() as f64, g.rightTrigger().value() as f64],
                ..Default::default()
            };
            let buttons: [(&'static str, Option<Retained<GCControllerButtonInput>>); 14] = [
                ("A", Some(g.buttonA())),
                ("B", Some(g.buttonB())),
                ("X", Some(g.buttonX())),
                ("Y", Some(g.buttonY())),
                ("LB", Some(g.leftShoulder())),
                ("RB", Some(g.rightShoulder())),
                ("LS", g.leftThumbstickButton()),
                ("RS", g.rightThumbstickButton()),
                ("Start", Some(g.buttonMenu())),
                ("Back", g.buttonOptions()),
                ("Up", Some(d.up())),
                ("Down", Some(d.down())),
                ("Left", Some(d.left())),
                ("Right", Some(d.right())),
            ];
            for (name, b) in buttons {
                if b.is_some_and(|b| b.isPressed()) {
                    state.down.insert(name);
                }
            }
            Some(Pad {
                id: c as *const GCController as u64,
                name: c.vendorName().map_or_else(|| kind.clone(), |n| n.to_string()),
                device: match kind.as_str() {
                    k if k.contains("Dual") => Device::Playstation,
                    k if k.contains("Switch") || k.contains("Joy-Con") => Device::Switch,
                    _ => Device::Xbox,
                },
                state,
            })
        }
    }
}

#[cfg(windows)]
mod system {
    use gilrs::{Axis, Button, Gilrs};
    use voxel_net::pad::{Device, PadState};

    use super::Pad;

    pub struct System(Gilrs);

    pub fn wait(seconds: f64) {
        std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
    }

    const BUTTONS: [(Button, &str); 14] = [
        (Button::South, "A"),
        (Button::East, "B"),
        (Button::West, "X"),
        (Button::North, "Y"),
        (Button::LeftTrigger, "LB"),
        (Button::RightTrigger, "RB"),
        (Button::LeftThumb, "LS"),
        (Button::RightThumb, "RS"),
        (Button::Select, "Back"),
        (Button::Start, "Start"),
        (Button::DPadUp, "Up"),
        (Button::DPadDown, "Down"),
        (Button::DPadLeft, "Left"),
        (Button::DPadRight, "Right"),
    ];

    impl System {
        pub fn new() -> Result<Self, String> {
            Gilrs::new().map(Self).map_err(|e| e.to_string())
        }

        pub fn read(&mut self) -> Vec<Pad> {
            while self.0.next_event().is_some() {}
            let all = self.0.gamepads();
            all.map(|(id, g)| {
                let v = |a: Axis| g.value(a) as f64;
                let t = |b: Button| g.button_data(b).map_or(0.0, |d| d.value() as f64);
                Pad {
                    id: usize::from(id) as u64,
                    name: g.name().to_string(),
                    device: g.vendor_id().map_or(Device::Xbox, Device::of_vendor),
                    state: PadState {
                        down: BUTTONS.iter().filter(|b| g.is_pressed(b.0)).map(|b| b.1).collect(),
                        left: [v(Axis::LeftStickX), v(Axis::LeftStickY)],
                        right: [v(Axis::RightStickX), v(Axis::RightStickY)],
                        triggers: [t(Button::LeftTrigger2), t(Button::RightTrigger2)],
                    },
                }
            })
            .collect()
        }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::time::Instant;

    use evdev::{AbsoluteAxisCode as Abs, Device as Dev, KeyCode as Key};
    use voxel_net::pad::{Device, PadState};

    use super::Pad;

    /// Seconds between looks for controllers that came or went.
    const LOOK_EVERY: f64 = 2.0;

    #[derive(Default)]
    pub struct System {
        open: BTreeMap<PathBuf, Dev>,
        /// Devices that are no controllers.
        others: std::collections::BTreeSet<PathBuf>,
        looked: Option<Instant>,
    }

    pub fn wait(seconds: f64) {
        std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
    }

    /// Left, right, up, down of a stick or trigger as the driver counts.
    type Ranges = BTreeMap<u16, (i32, i32, i32)>;

    impl System {
        pub fn new() -> Result<Self, String> {
            Ok(Self::default())
        }

        fn look(&mut self) {
            if self.looked.is_some_and(|t| t.elapsed().as_secs_f64() < LOOK_EVERY) {
                return;
            }
            self.looked = Some(Instant::now());
            let now: Vec<PathBuf> = std::fs::read_dir("/dev/input")
                .map(|d| d.flatten().map(|e| e.path()).collect())
                .unwrap_or_default();
            self.others.retain(|p| now.contains(p));
            for p in now {
                let event = p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("event"));
                if !event || self.open.contains_key(&p) || self.others.contains(&p) {
                    continue;
                }
                // One that cannot be opened yet (its rights come a moment
                // later) is tried again.
                let Ok(d) = Dev::open(&p) else { continue };
                let pad = d.supported_keys().is_some_and(|k| k.contains(Key::BTN_SOUTH));
                if pad && d.supported_absolute_axes().is_some_and(|a| a.contains(Abs::ABS_X)) {
                    self.open.insert(p, d);
                } else {
                    self.others.insert(p);
                }
            }
        }

        pub fn read(&mut self) -> Vec<Pad> {
            self.look();
            let mut out = Vec::new();
            self.open.retain(|path, d| {
                let (Ok(keys), Ok(axes)) = (d.get_key_state(), d.get_absinfo()) else {
                    return false;
                };
                let ranges: Ranges = axes.map(|(a, i)| (a.0, (i.minimum(), i.value(), i.maximum()))).collect();
                let vendor = d.input_id().vendor();
                let id = path
                    .to_string_lossy()
                    .bytes()
                    .fold(7u64, |h, b| h.wrapping_mul(131).wrapping_add(b as u64));
                out.push(Pad {
                    id,
                    name: d.name().unwrap_or("controller").to_string(),
                    device: Device::of_vendor(vendor),
                    state: state(&|k| keys.contains(k), &ranges, Device::of_vendor(vendor)),
                });
                true
            });
            out
        }
    }

    /// The kernel's names, made the engine's.
    fn state(down: &dyn Fn(Key) -> bool, axes: &Ranges, device: Device) -> PadState {
        // From -1 to 1, and from 0 to 1.
        let both = |a: Abs| {
            let Some(&(lo, v, hi)) = axes.get(&a.0) else { return 0.0 };
            if hi <= lo {
                return 0.0;
            }
            // A stick at rest may stand on either side of the middle.
            let x = (v as f64 - lo as f64) / (hi as f64 - lo as f64) * 2.0 - 1.0;
            if x.abs() < 0.01 { 0.0 } else { x.clamp(-1.0, 1.0) }
        };
        let one = |a: Abs| axes.contains_key(&a.0).then(|| (both(a) + 1.0) * 0.5);
        let has = |a: Abs| axes.contains_key(&a.0);
        // Over Bluetooth some have the right stick where others have the
        // triggers.
        let pedals = has(Abs::ABS_GAS) || has(Abs::ABS_BRAKE);
        let (rx, ry, lt, rt) = if pedals {
            (Abs::ABS_Z, Abs::ABS_RZ, Abs::ABS_BRAKE, Abs::ABS_GAS)
        } else {
            (Abs::ABS_RX, Abs::ABS_RY, Abs::ABS_Z, Abs::ABS_RZ)
        };
        let trigger = |a: Abs, k: Key| one(a).unwrap_or(0.0).max(f64::from(down(k)));
        // The top and left buttons: Sony's and Nintendo's drivers name them
        // by place, the others by the letter on them (BTN_X is BTN_NORTH).
        let by_place = matches!(device, Device::Playstation | Device::Switch);
        let (x, y) = if by_place {
            (Key::BTN_WEST, Key::BTN_NORTH)
        } else {
            (Key::BTN_NORTH, Key::BTN_WEST)
        };
        let (hx, hy) = (both(Abs::ABS_HAT0X), both(Abs::ABS_HAT0Y));
        let buttons = [
            ("A", down(Key::BTN_SOUTH)),
            ("B", down(Key::BTN_EAST)),
            ("X", down(x)),
            ("Y", down(y)),
            ("LB", down(Key::BTN_TL)),
            ("RB", down(Key::BTN_TR)),
            ("LS", down(Key::BTN_THUMBL)),
            ("RS", down(Key::BTN_THUMBR)),
            ("Back", down(Key::BTN_SELECT)),
            ("Start", down(Key::BTN_START)),
            ("Up", hy < -0.5 || down(Key::BTN_DPAD_UP)),
            ("Down", hy > 0.5 || down(Key::BTN_DPAD_DOWN)),
            ("Left", hx < -0.5 || down(Key::BTN_DPAD_LEFT)),
            ("Right", hx > 0.5 || down(Key::BTN_DPAD_RIGHT)),
        ];
        PadState {
            down: buttons.iter().filter(|b| b.1).map(|b| b.0).collect(),
            left: [both(Abs::ABS_X), -both(Abs::ABS_Y)],
            right: [both(rx), -both(ry)],
            triggers: [trigger(lt, Key::BTN_TL2), trigger(rt, Key::BTN_TR2)],
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn drivers_name_things_differently() {
            let axes = |list: &[(Abs, i32, i32, i32)]| list.iter().map(|a| (a.0.0, (a.1, a.2, a.3))).collect::<Ranges>();
            // A wired Xbox controller: X down, right stick up, right
            // trigger pulled.
            let wired = axes(&[
                (Abs::ABS_X, -32768, 0, 32767),
                (Abs::ABS_Y, -32768, 32767, 32767),
                (Abs::ABS_RX, -32768, 0, 32767),
                (Abs::ABS_RY, -32768, -32768, 32767),
                (Abs::ABS_Z, 0, 0, 1023),
                (Abs::ABS_RZ, 0, 1023, 1023),
                (Abs::ABS_HAT0X, -1, 1, 1),
            ]);
            let s = state(&|k| k == Key::BTN_NORTH, &wired, Device::Xbox);
            assert_eq!(s.down.iter().copied().collect::<Vec<_>>(), ["Right", "X"]);
            assert_eq!((s.left, s.right, s.triggers), ([0.0, -1.0], [0.0, 1.0], [0.0, 1.0]));
            // The same key on a PlayStation controller is the triangle.
            let s = state(&|k| k == Key::BTN_NORTH, &wired, Device::Playstation);
            assert!(s.down.contains("Y"));
            // Over Bluetooth: the right stick on Z, the triggers as pedals.
            let blue = axes(&[
                (Abs::ABS_X, 0, 32768, 65535),
                (Abs::ABS_Y, 0, 32768, 65535),
                (Abs::ABS_Z, 0, 65535, 65535),
                (Abs::ABS_RZ, 0, 32768, 65535),
                (Abs::ABS_BRAKE, 0, 1023, 1023),
                (Abs::ABS_GAS, 0, 0, 1023),
            ]);
            let s = state(&|_| false, &blue, Device::Xbox);
            assert_eq!((s.left, s.right, s.triggers), ([0.0, 0.0], [1.0, 0.0], [1.0, 0.0]));
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod system {
    use super::Pad;

    pub struct System;

    pub fn wait(seconds: f64) {
        std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
    }

    impl System {
        pub fn new() -> Result<Self, String> {
            Err("not on this system yet".into())
        }

        pub fn read(&mut self) -> Vec<Pad> {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_one_touched_last_plays() {
        let pad = |id: u64, down: &[&'static str], left: [f64; 2]| Pad {
            id,
            name: String::new(),
            device: Device::Xbox,
            state: PadState {
                down: down.iter().copied().collect(),
                left,
                ..Default::default()
            },
        };
        let mut p = Pads::default();
        let still = [0.05, 0.0];
        assert!(p.pick(vec![pad(1, &[], still), pad(2, &[], still)]).is_none(), "nobody touched one");
        assert_eq!(p.pick(vec![pad(1, &[], still), pad(2, &["A"], still)]).unwrap().id, 2);
        assert_eq!(p.pick(vec![pad(1, &[], [0.06, 0.0]), pad(2, &[], still)]).unwrap().id, 2);
        assert_eq!(p.pick(vec![pad(1, &["B"], still), pad(2, &[], still)]).unwrap().id, 1);
        assert!(p.pick(vec![pad(2, &[], still)]).is_none(), "it was unplugged");
    }
}
