//! `cubiq serve` (a dedicated game server) and `cubiq bots` (headless
//! players for load and network tests).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use voxel_api::{Session, SessionConfig};
use voxel_net::client::{Controls, GameClient};
use voxel_net::core::{LogLine, ServerCore};
use voxel_net::proto::Action;
use voxel_net::server::{GameServer, ServerConfig};

#[derive(clap::Args, Debug, Clone)]
pub struct ServeArgs {
    /// The project folder, or a packaged game (the .app, or the folder
    /// with the program): the project's source is not needed.
    pub project: PathBuf,
    #[command(flatten)]
    pub options: ServeOptions,
}

#[derive(clap::Args, Debug, Clone)]
pub struct ServeOptions {
    /// World to play (default: the project's default world).
    #[arg(long)]
    pub world: Option<String>,
    /// UDP port to listen on, on every network interface.
    #[arg(long, default_value_t = voxel_net::DEFAULT_PORT)]
    pub port: u16,
    /// Join key players must give (default: a new random key). Over the
    /// internet keep the random one: short keys can be guessed.
    #[arg(long)]
    pub key: Option<String>,
    /// Most players at once, 1 to 256 (default 64, or what the game's
    /// scripts set with game.set_limits{players = n}, which wins). The
    /// tool play_load_test says how many the game holds.
    #[arg(long, value_parser = clap::value_parser!(u16).range(1..=voxel_net::MAX_PLAYERS_CEILING as i64))]
    pub max_players: Option<u16>,
    /// Stop after this many seconds (default: run until stopped).
    #[arg(long)]
    pub seconds: Option<f64>,
    /// Do not record telemetry. By default the server writes what players
    /// do (anonymous: player names are salted hashes, chat text is never
    /// kept) to <project>/telemetry/ for the telemetry_report tool.
    #[arg(long)]
    pub no_telemetry: bool,
}

#[derive(clap::Args, Debug, Clone)]
pub struct BotsArgs {
    /// Server address, host:port.
    pub addr: String,
    #[arg(long, default_value_t = 8)]
    pub count: usize,
    #[arg(long, default_value = "")]
    pub key: String,
    #[arg(long, default_value_t = 60.0)]
    pub seconds: f64,
    /// Play over a bad connection: percent of packets lost each way...
    #[arg(long, default_value_t = 0.0)]
    pub loss: f64,
    /// ...milliseconds each packet takes, each way...
    #[arg(long, default_value_t = 0.0)]
    pub delay: f64,
    /// ...and up to how much longer some take.
    #[arg(long, default_value_t = 0.0)]
    pub jitter: f64,
    /// Times a second each bot digs a hole.
    #[arg(long, default_value_t = 0.0)]
    pub digs: f64,
    /// A folder of the same game that the bots have files of already, like
    /// players who installed it (without it, they fetch all of them)
    #[arg(long)]
    pub have: Option<PathBuf>,
}

pub fn serve(a: &ServeArgs) -> i32 {
    serve_game(&a.project, &a.options)
}

/// Serve the project or packaged game at `project`.
pub fn serve_game(project: &std::path::Path, a: &ServeOptions) -> i32 {
    match serve_inner(project, a) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("cubiq serve: {e}");
            1
        }
    }
}

fn serve_inner(project: &std::path::Path, a: &ServeOptions) -> Result<(), String> {
    let project = crate::player::playable(project)?;
    let parent = project.parent().ok_or("the project needs a parent folder")?.to_path_buf();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(parent),
    });
    s.project_open(&project.to_string_lossy()).map_err(|e| e.to_string())?;
    let world = match &a.world {
        Some(w) => w.clone(),
        None => s
            .project_info()
            .map_err(|e| e.to_string())?
            .default_world
            .ok_or("the project has no default world; pass --world")?,
    };
    s.world_open(&world).map_err(|e| e.to_string())?;
    let (world, files) = s.snapshot_files().map_err(|e| e.to_string())?;
    s.close();
    let mut core = ServerCore::new(&project.join(".voxel").join("serve").join("server"), &world, files, "dedicated")?;
    if let Some(n) = a.max_players {
        core.limits.players = n.into();
    }
    let scripts = voxel_script::load_dir(&project)?;
    for p in voxel_script::check(&scripts) {
        eprintln!("error: {}", crate::editor::play::problem_line(&p));
    }
    println!("{} scripts loaded", scripts.len());
    core.rules = Some(Box::new(voxel_script::ScriptRules::new(scripts)?.with_project_root(&project)));
    crate::npc_brain::install(&project);
    let telemetry = if a.no_telemetry {
        None
    } else {
        match voxel_net::telemetry::Recorder::start(&project, &world, "players") {
            Ok(r) => {
                println!(
                    "telemetry: recording anonymous play to {}/ (--no-telemetry to turn off)",
                    voxel_net::telemetry::DIR
                );
                core.rules = Some(r.wrap(core.rules.take()));
                Some(r)
            }
            Err(e) => {
                eprintln!("telemetry off: {e}");
                None
            }
        }
    };
    let mut watcher = voxel_script::Watcher::new(&project);
    let key = a.key.clone().unwrap_or_else(voxel_net::new_key);
    let srv = GameServer::start(
        core,
        ServerConfig {
            bind: format!("0.0.0.0:{}", a.port),
            key: Some(key.clone()),
        },
    )?;
    println!("Serving world '{world}' on port {} with key {key}", srv.addr.port());
    if let Some(i) = srv.invite() {
        println!("Players join with: cubiq play <the game> --join {} --key {}", i.address, i.key);
        println!("(a packaged game takes --join and --key too; so does a menu with game.play_together or game.join)");
    }
    let t0 = Instant::now();
    let mut last = Instant::now();
    loop {
        match watcher.poll() {
            Some(Ok((rules, problems))) => {
                for p in &problems {
                    eprintln!("error: {}", crate::editor::play::problem_line(p));
                }
                println!("scripts reloaded ({})", rules.scripts().len());
                let rules: Box<dyn voxel_net::core::GameRules> = match &telemetry {
                    Some(t) => t.wrap(Some(Box::new(rules))),
                    None => Box::new(rules),
                };
                srv.with_core(move |core| core.rules = Some(rules));
            }
            Some(Err(e)) => eprintln!("error: scripts not reloaded: {e}"),
            None => {}
        }
        for l in srv.log.try_iter() {
            match l {
                LogLine::Info(t) => println!("{t}"),
                LogLine::Error(t) => eprintln!("error: {t}"),
            }
        }
        if last.elapsed() > Duration::from_secs(10) {
            last = Instant::now();
            let st = srv.stats.lock().unwrap().clone();
            println!(
                "tick {}  {:.2} ms  players {}  out {:.1} KB/s  in {:.1} KB/s",
                st.tick,
                st.tick_ms,
                st.players.len(),
                st.bytes_out_per_s / 1024.0,
                st.bytes_in_per_s / 1024.0
            );
        }
        if a.seconds.is_some_and(|s| t0.elapsed().as_secs_f64() > s) {
            if let Some(t) = &telemetry {
                t.flush();
            }
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A small deterministic random walk per bot.
struct Walk {
    state: u64,
    dir: [f64; 2],
    until: f64,
}

impl Walk {
    fn next(&mut self) -> f64 {
        self.state = self.state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.state >> 11) as f64 / (1u64 << 53) as f64
    }

    fn controls(&mut self, now: f64) -> Controls {
        if now >= self.until {
            let a = self.next() * std::f64::consts::TAU;
            let go = self.next() > 0.2;
            self.dir = if go { [a.cos(), a.sin()] } else { [0.0, 0.0] };
            self.until = now + 1.0 + self.next() * 3.0;
        }
        let yaw = self.dir[1].atan2(self.dir[0]).to_degrees();
        Controls {
            dir_xz: self.dir,
            yaw_deg: yaw,
            pitch_deg: 0.0,
            jump: self.next() < 0.01,
            run: false,
            ..Default::default()
        }
    }
}

pub fn bots(a: &BotsArgs) -> i32 {
    let base = std::env::temp_dir().join(format!("voxel-bots-{}", std::process::id()));
    let mut bots = Vec::new();
    let mut addr = a.addr.clone();
    let mut bad = None;
    if a.loss + a.delay + a.jitter > 0.0 {
        use std::net::ToSocketAddrs;
        let w = voxel_net::badnet::Weather {
            loss: a.loss / 100.0,
            delay_ms: a.delay,
            jitter_ms: a.jitter,
        };
        let to = a.addr.to_socket_addrs().ok().and_then(|mut l| l.next());
        match to.map(|to| voxel_net::badnet::BadNet::start(to, w)) {
            Some(Ok(b)) => {
                addr = b.addr.to_string();
                bad = Some(b);
            }
            Some(Err(e)) => eprintln!("{e}"),
            None => eprintln!("{}: no address", a.addr),
        }
        if bad.is_none() {
            return 1;
        }
    }
    let have: Vec<_> = a.have.iter().cloned().collect();
    for i in 0..a.count {
        let name = format!("bot{}", i + 1);
        match GameClient::connect_with(&addr, &name, &a.key, &base.join(&name), have.clone(), Default::default()) {
            Ok(c) => bots.push((
                c,
                Walk {
                    state: 0x9E37_79B9_7F4A_7C15 ^ i as u64,
                    dir: [0.0; 2],
                    until: 0.0,
                },
            )),
            Err(e) => {
                eprintln!("{name}: {e}");
            }
        }
    }
    if bots.is_empty() {
        return 1;
    }
    println!("{} bots walking on {} for {} s", bots.len(), a.addr, a.seconds);
    let t0 = Instant::now();
    let mut last = Instant::now();
    let mut prev = t0;
    let mut code = 0;
    let (mut waiting, all) = (bots.len(), bots.len());
    while t0.elapsed().as_secs_f64() < a.seconds {
        let now = t0.elapsed().as_secs_f64();
        let dt = prev.elapsed().as_secs_f64();
        prev = Instant::now();
        for (c, w) in &mut bots {
            let ctl = w.controls(now);
            c.core.update(dt, ctl);
            if c.core.ready && w.next() < dt * a.digs {
                let at = c.core.feet() + glam::DVec3::new(ctl.yaw_deg.to_radians().cos(), 0.0, ctl.yaw_deg.to_radians().sin()) * 1.5;
                c.core.act(Action::Dig {
                    at: at.to_array(),
                    radius: 0.3,
                });
            }
            if ((now * 10.0) as u64).is_multiple_of(20) {
                c.core.ping(now);
            }
            for e in c.poll(now) {
                eprintln!("{}: {e}", c.core.name);
            }
        }
        let without = bots.iter().filter(|(c, _)| !c.core.ready).count();
        if without < waiting {
            waiting = without;
            let kb = bots.iter().map(|b| b.0.core.stats.bytes_in).sum::<u64>() / 1024 / bots.len() as u64;
            println!("{now:.1} s: the world reached {} of {all} bots ({kb} KB per bot)", all - without);
        }
        bots.retain(|(c, _)| {
            if c.lost() {
                eprintln!("{} lost the connection", c.core.name);
            }
            !c.lost()
        });
        if bots.is_empty() {
            code = 1;
            break;
        }
        if last.elapsed() > Duration::from_secs(5) {
            last = Instant::now();
            let n = bots.len() as f64;
            let rtt = bots.iter().map(|b| b.0.core.stats.rtt_ms).sum::<f64>() / n;
            let corr: u64 = bots.iter().map(|b| b.0.core.stats.corrections).sum();
            let kin: u64 = bots.iter().map(|b| b.0.core.stats.bytes_in).sum();
            println!(
                "{:.0} s: {} bots, ping {rtt:.0} ms, corrections {corr}, received {:.1} KB/s per bot, longest wait for news {:.0} ms",
                now,
                bots.len(),
                kin as f64 / 1024.0 / now / n,
                bots.iter().map(|b| b.0.core.stats.longest_gap_ms).fold(0.0, f64::max)
            );
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    if waiting > 0 {
        eprintln!("the world did not reach {waiting} of {all} bots");
        code = 1;
    }
    drop(bots);
    // Time to say goodbye: otherwise their names stay taken for a while.
    std::thread::sleep(Duration::from_millis(400));
    drop(bad);
    let _ = std::fs::remove_dir_all(&base);
    code
}
