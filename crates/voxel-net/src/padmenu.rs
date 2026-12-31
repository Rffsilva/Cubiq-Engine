//! Menus and conversations with a controller, on a client no window shows
//! (a bot's). The window does the same on what it draws.

use voxel_ui::glass::lang::{self, Deed, Steer};

use crate::client::ClientCore;
use crate::pad::PadFrame;

/// Where a controller stands: the thing with the focus on a screen, and
/// the answer in a conversation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadAt {
    pub screen: Option<String>,
    pub focus: Option<String>,
    pub node: Option<String>,
    /// Counted from 0.
    pub answer: u32,
}

/// The answer a controller stands on after this frame, and whether it was
/// picked.
pub fn answer(at: u32, count: usize, f: &PadFrame) -> (u32, bool) {
    use voxel_ui::glass::lang::Way;
    let n = count.max(1) as u32;
    let at = at.min(n - 1);
    let at = match f.way {
        Some(Way::Up) => (at + n - 1) % n,
        Some(Way::Down) => (at + 1) % n,
        _ => at,
    };
    (at, count > 0 && f.pressed("menu_select"))
}

impl ClientCore {
    /// A conversation or a menu has the controls: the character stands
    /// still, and a controller moves on the screen.
    pub fn in_menu(&self) -> bool {
        self.dialogue.is_some() || self.menu_layout().is_some()
    }

    fn menu_layout(&self) -> Option<voxel_ui::Layout> {
        if self.first_person.pointer.world_clicks {
            return None;
        }
        let l = self.session.ui_get(self.ui.screen.as_ref()?).ok()?;
        let own = if self.ui_own.0 == self.ui.screen {
            self.ui_own.1.clone()
        } else {
            Default::default()
        };
        if let Some(g) = &l.glass
            && !lang::takes_mouse(&g.glass, &g.fonts.0, &self.ui.values, &own)
        {
            return None;
        }
        let placed = l.place(1920.0, 1080.0, &self.ui_values());
        placed.iter().any(|e| e.click || e.kind == voxel_ui::Kind::Input).then_some(l)
    }

    /// What a controller does on the conversation or menu that shows.
    pub fn pad_menu(&mut self, f: &PadFrame) {
        if let Some(d) = &self.dialogue {
            if self.pad_at.node.as_ref() != Some(&d.node) {
                (self.pad_at.node, self.pad_at.answer) = (Some(d.node.clone()), 0);
            }
            let (at, picked) = answer(self.pad_at.answer, d.choices.len(), f);
            self.pad_at.answer = at;
            if picked {
                self.pad_at.node = None;
                self.dialogue_choose(at);
            }
            return;
        }
        let Some(l) = self.menu_layout() else {
            self.pad_at = PadAt::default();
            return;
        };
        if self.pad_at.screen != self.ui.screen {
            (self.pad_at.screen, self.pad_at.focus) = (self.ui.screen.clone(), None);
        }
        // The menu button is the game's when it has a menu of its own.
        let back = f.pressed("menu_back") || (f.pressed("menu") && !self.first_person.keys.own_menu);
        let other = f.pressed("menu_other");
        let Some(g) = &l.glass else {
            let placed = l.place(1920.0, 1080.0, &self.ui_values());
            self.pad_at.focus = voxel_ui::steer(&placed, self.pad_at.focus.as_deref(), f.way);
            if back && placed.iter().any(|e| e.id == "close" && e.kind == voxel_ui::Kind::Button) {
                self.ui_click("close", false, false);
            }
            if let Some(id) = self.pad_at.focus.clone().filter(|_| other || f.pressed("menu_select")) {
                self.ui_click(&id, other, false);
            }
            return;
        };
        if self.ui_own.0 != self.ui.screen {
            self.ui_own = (self.ui.screen.clone(), Default::default());
        }
        let mut todo = vec![];
        if let Some(w) = f.way {
            todo.push(Steer::Go(w));
        }
        if f.pressed("menu_select") || other {
            todo.push(Steer::Select);
        }
        if back {
            todo.push(Steer::Back);
        }
        if todo.is_empty() && self.pad_at.focus.is_none() {
            todo.push(Steer::Look);
        }
        for what in todo {
            let at = &mut self.pad_at.focus;
            let Some(deeds) = lang::steer(&g.glass, &g.fonts.0, &self.ui.values, &mut self.ui_own.1, at, what) else {
                continue;
            };
            for d in deeds {
                match d {
                    Deed::Click(id) => self.ui_click(&id, other, false),
                    Deed::Change(id, v) => self.ui_input(&id, &voxel_ui::glass::told(&v)),
                }
            }
        }
    }
}
