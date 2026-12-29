//! Playing together without the editor: the built-in "Play together"
//! screen (`game.play_together`), and going to a friend's game and back
//! while the program runs (`game.join`, `game.leave`).
//!
//! A friend's game is fetched on a thread of its own; the player stays in
//! their own game until the other one is ready, so a wrong address or key
//! costs nothing.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use voxel_egui::egui::{self, Color32};
use voxel_net::client::GameClient;
use voxel_net::fetch::Progress;
use voxel_net::host::{Invite, Together, read_address};
use voxel_net::lan::Nearby;

/// Longest wait for a friend's world while nothing of it arrives.
pub const PATIENCE: Duration = Duration::from_secs(120);
/// Seconds a problem stays on screen when the "Play together" screen is
/// closed.
const NOTICE_SECS: f64 = 8.0;

/// What the screen asks the program to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Let others into the running game, with this key ("": anyone may
    /// join).
    Host {
        key: String,
    },
    StopHosting,
    /// Go to another game.
    Join {
        address: String,
        key: String,
        /// The name to join with (`game.join` `{name}`); None: the one on
        /// the screen.
        name: Option<String>,
    },
    /// Back to the player's own game.
    Leave,
}

/// The "Play together" screen and what it knows.
#[derive(Debug, Default)]
pub struct TogetherUi {
    pub open: bool,
    /// How the game set the screen up.
    pub setup: Together,
    pub name: String,
    pub address: String,
    pub key: String,
    /// The key others need, typed before hosting ("": none).
    pub host_key: String,
    /// Games of the same game on this network, looked at now and then.
    pub nearby: Vec<Nearby>,
    /// When the list was last looked at (seconds since start).
    pub looked: f64,
    /// How others join this game, while they can.
    pub invite: Option<Invite>,
    /// On the way to another game.
    pub joining: bool,
    /// How much of its files is here, when there are any to fetch.
    pub progress: Arc<Progress>,
    /// In someone else's game.
    pub away: bool,
    /// What went wrong last, and when (seconds since start).
    pub problem: Option<(String, f64)>,
}

impl TogetherUi {
    pub fn failed(&mut self, why: String, now: f64) {
        self.joining = false;
        self.problem = Some((why, now));
    }

    /// "Joining...", with how far it is.
    fn on_the_way(&self) -> String {
        let word = self.setup.word("joining");
        match self.progress.bytes() {
            (_, 0) => word.to_string(),
            (got, total) => format!("{word} {}%", got * 100 / total),
        }
    }

    /// The screen in the middle of the view; what the player asked for.
    pub fn draw(&mut self, ctx: &egui::Context, rect: egui::Rect) -> Option<Ask> {
        let mut ask = None;
        let mut close = false;
        let w = self.setup.clone();
        egui::Window::new(egui::RichText::new(w.word("title")).size(20.0))
            .id(egui::Id::unique("play together"))
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .fixed_pos(rect.center())
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                if self.away {
                    ui.label(w.word("joined"));
                    if ui.button(w.word("leave")).clicked() {
                        ask = Some(Ask::Leave);
                    }
                } else {
                    if !w.no_host {
                        self.host_part(ui, &w, &mut ask);
                    }
                    if !w.no_host && !w.no_join {
                        ui.separator();
                    }
                    if !w.no_join {
                        self.join_part(ui, &w, &mut ask);
                    }
                }
                if let Some((p, _)) = &self.problem {
                    ui.colored_label(Color32::from_rgb(255, 130, 110), p);
                }
                ui.separator();
                close = ui.button(w.word("close")).clicked();
            });
        if close {
            self.open = false;
        }
        ask
    }

    fn host_part(&mut self, ui: &mut egui::Ui, w: &Together, ask: &mut Option<Ask>) {
        let Some(i) = &self.invite else {
            ui.label(w.word("password"));
            ui.add(egui::TextEdit::singleline(&mut self.host_key).desired_width(260.0));
            if ui.button(w.word("host")).clicked() {
                *ask = Some(Ask::Host {
                    key: self.host_key.trim().to_string(),
                });
            }
            return;
        };
        ui.label(w.word("hosting"));
        egui::Grid::new("invite").num_columns(2).show(ui, |ui| {
            ui.label(w.word("address"));
            ui.monospace(&i.address);
            ui.end_row();
            if !i.key.is_empty() {
                ui.label(w.word("key"));
                ui.monospace(&i.key);
                ui.end_row();
            }
        });
        ui.weak(w.word("network"));
        ui.horizontal(|ui| {
            if ui.button(w.word("copy")).clicked() {
                ui.ctx().copy_text(i.line());
            }
            if ui.button(w.word("stop")).clicked() {
                *ask = Some(Ask::StopHosting);
            }
        });
    }

    fn join_part(&mut self, ui: &mut egui::Ui, w: &Together, ask: &mut Option<Ask>) {
        ui.strong(w.word("join_title"));
        // Games on this network: one click joins, after the key when one
        // is needed.
        ui.label(w.word("nearby"));
        if self.nearby.is_empty() {
            ui.weak(w.word("nobody"));
        }
        let mut picked = None;
        for n in &self.nearby {
            ui.horizontal(|ui| {
                let mut line = format!("{}  ({} {})", n.name, n.players, w.word("players"));
                if n.locked {
                    line += &format!(", {}", w.word("locked"));
                }
                let same = n.version == voxel_net::VERSION;
                if !same {
                    line += &format!(", {}", w.word("other_version"));
                }
                ui.label(line);
                let can = same && !self.joining && !self.name.trim().is_empty();
                if ui.add_enabled(can, egui::Button::new(w.word("join"))).clicked() {
                    picked = Some(n.clone());
                }
            });
        }
        if let Some(n) = picked {
            self.address = n.address.clone();
            if n.locked && self.key.trim().is_empty() {
                self.problem = Some((format!("{}: {}", n.name, w.word("locked")), 0.0));
            } else {
                self.problem = None;
                *ask = Some(Ask::Join {
                    address: n.address,
                    key: if n.locked { self.key.trim().to_string() } else { String::new() },
                    name: None,
                });
            }
        }
        egui::Grid::new("join").num_columns(2).show(ui, |ui| {
            for (word, value) in [("name", &mut self.name), ("address", &mut self.address), ("key", &mut self.key)] {
                ui.label(w.word(word));
                ui.add(egui::TextEdit::singleline(value).desired_width(260.0));
                ui.end_row();
            }
        });
        // Address and key pasted together, the way "Copy" gives them.
        if let (_, Some(key)) = read_address(&self.address) {
            self.address = self.address.split_whitespace().next().unwrap_or_default().to_string();
            self.key = key;
        }
        if self.joining {
            ui.label(self.on_the_way());
            return;
        }
        let ready = !self.address.trim().is_empty() && !self.name.trim().is_empty();
        if ui.add_enabled(ready, egui::Button::new(w.word("join"))).clicked() {
            self.problem = None;
            *ask = Some(Ask::Join {
                address: read_address(&self.address).0,
                key: self.key.trim().to_string(),
                name: None,
            });
        }
    }

    /// The same news without the screen, for games with a menu of their
    /// own: on the way, or why it did not work.
    pub fn notice(&self, now: f64) -> Option<(String, Color32)> {
        if self.open {
            return None;
        }
        if self.joining {
            return Some((self.on_the_way(), Color32::WHITE));
        }
        let (text, at) = self.problem.as_ref()?;
        (now - at < NOTICE_SECS).then(|| (text.clone(), Color32::from_rgb(255, 130, 110)))
    }
}

/// On the way to another game.
pub struct Trip {
    pub address: String,
    pub started: Instant,
    pub progress: Arc<Progress>,
    pub arrived: Receiver<Result<GameClient, String>>,
}

impl Trip {
    /// Set out. The other game's copy goes into `dir`; files that one of
    /// `others` holds already are not fetched.
    pub fn start(address: String, key: String, name: String, dir: PathBuf, others: Vec<PathBuf>) -> Result<Self, String> {
        let (tx, arrived) = crossbeam_channel::bounded(1);
        let started = Instant::now();
        let to = address.clone();
        let progress = Arc::new(Progress::default());
        let seen = progress.clone();
        std::thread::Builder::new()
            .name("join-game".into())
            .spawn(move || {
                let _ = tx.send(fetch(&to, &key, &name, &dir, others, &seen, started));
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            address,
            started,
            progress,
            arrived,
        })
    }
}

fn fetch(
    address: &str,
    key: &str,
    name: &str,
    dir: &Path,
    others: Vec<PathBuf>,
    progress: &Arc<Progress>,
    started: Instant,
) -> Result<GameClient, String> {
    let mut c = GameClient::connect_with(address, name, key, dir, others, progress.clone())?;
    let mut news = (0, Instant::now());
    while !c.core.ready {
        let problems = c.poll(started.elapsed().as_secs_f64());
        if c.lost() {
            let why = problems.into_iter().next();
            return Err(why.unwrap_or_else(|| "the connection to the game was lost".into()));
        }
        let got = c.core.stats.bytes_in;
        if got != news.0 {
            news = (got, Instant::now());
        }
        if news.1.elapsed() > PATIENCE {
            return Err(format!("{address}: the world did not arrive"));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(c)
}

/// The name this player joins others' games with.
pub fn friends_name(st: &super::EditorState) -> String {
    // One given on the command line (or in the editor) counts.
    if st.player.is_none() || st.author != crate::player::PLAYER_NAME {
        return st.author.clone();
    }
    own_name(Path::new(&st.project.root))
}

/// The name a player has in others' games: the one they chose last, or a
/// made-up one that stays theirs (what a game saves goes by name, and two
/// friends cannot both be "player").
pub fn own_name(project_root: &Path) -> String {
    let file = name_file(project_root);
    if let Ok(n) = std::fs::read_to_string(&file)
        && !n.trim().is_empty()
    {
        return n.trim().to_string();
    }
    let name = format!("player-{}", &voxel_net::new_key()[..4]);
    keep_name(project_root, &name);
    name
}

pub fn keep_name(project_root: &Path, name: &str) {
    let file = name_file(project_root);
    let saved = file
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|_| std::fs::write(&file, name));
    if let Err(e) = saved {
        log::warn!("{}: {e}", file.display());
    }
}

fn name_file(project_root: &Path) -> PathBuf {
    project_root.join(".voxel").join("play").join("name.txt")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_stays() {
        let d = tempfile::tempdir().unwrap();
        let n = own_name(d.path());
        assert!(n.starts_with("player-") && n.len() == 11, "{n}");
        assert_eq!(own_name(d.path()), n);
        keep_name(d.path(), "Ana");
        assert_eq!(own_name(d.path()), "Ana");
    }

    #[test]
    fn notices_only_without_the_screen() {
        let mut t = TogetherUi::default();
        assert_eq!(t.notice(0.0), None);
        t.joining = true;
        assert_eq!(t.notice(0.0).unwrap().0, "Joining...");
        t.failed("wrong key".into(), 5.0);
        assert!(!t.joining);
        assert_eq!(t.notice(6.0).unwrap().0, "wrong key");
        assert_eq!(t.notice(5.0 + NOTICE_SECS), None);
        t.open = true;
        assert_eq!(t.notice(6.0), None);
    }
}
