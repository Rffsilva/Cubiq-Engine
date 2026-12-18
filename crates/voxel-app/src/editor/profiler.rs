//! Profiler and debugging workspace: where frame time, GPU time, memory and
//! streaming go, live. Later phases add panels (entities, scripts,
//! network) to the same workspace.

use std::collections::VecDeque;

use voxel_egui::egui;

use crate::engine::{DEBUG_VIEWS, Engine};
use crate::machine;
use crate::stats::Percentiles;

const KEEP: usize = 600;

pub struct Profiler {
    /// Frame interval (ms), CPU work in the frame (ms), GPU total (ms).
    frames: VecDeque<(f64, f64, f64)>,
    passes: Vec<(&'static str, f64)>,
    pub paused: bool,
    pub last_edit_seq: u64,
    pub edits_seen: u64,
    mem_mb: Option<f64>,
    mem_tick: u32,
}

impl Profiler {
    pub fn new() -> Self {
        Self {
            frames: VecDeque::with_capacity(KEEP),
            passes: Vec::new(),
            paused: false,
            last_edit_seq: 0,
            edits_seen: 0,
            mem_mb: None,
            mem_tick: 0,
        }
    }

    pub fn note_edit(&mut self, seq: u64) {
        self.last_edit_seq = seq;
        self.edits_seen += 1;
    }

    pub fn record(&mut self, frame_ms: f64, cpu_ms: f64, eng: &Engine) {
        if self.paused {
            return;
        }
        let t = eng.renderer.timers.latest();
        let gpu: f64 = t.iter().map(|p| p.ms).sum();
        if !t.is_empty() {
            self.passes = t.iter().map(|p| (p.name, p.ms)).collect();
        }
        if self.frames.len() == KEEP {
            self.frames.pop_front();
        }
        self.frames.push_back((frame_ms, cpu_ms, gpu));
        self.mem_tick += 1;
        if self.mem_tick % 30 == 1 {
            self.mem_mb = machine::footprint_mb();
        }
    }

    pub fn frame_stats(&self) -> Percentiles {
        let v: Vec<f64> = self.frames.iter().map(|f| f.0).collect();
        Percentiles::of(&v)
    }

    /// Frame time graph with the 60 fps budget line.
    fn graph(&self, ui: &mut egui::Ui) {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(900.0), 90.0), egui::Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 2.0, egui::Color32::from_gray(20));
        let max_ms = 40.0;
        let y = |ms: f64| rect.bottom() - (ms.min(max_ms) / max_ms) as f32 * rect.height();
        for (ms, c) in [
            (16.67, egui::Color32::from_rgb(90, 160, 90)),
            (33.3, egui::Color32::from_rgb(160, 120, 60)),
        ] {
            p.hline(rect.x_range(), y(ms), egui::Stroke::new(1.0, c));
        }
        let n = self.frames.len().max(2);
        let dx = rect.width() / (KEEP - 1) as f32;
        let x0 = rect.right() - dx * (n - 1) as f32;
        let line = |sel: fn(&(f64, f64, f64)) -> f64, color: egui::Color32| {
            let pts: Vec<egui::Pos2> = self
                .frames
                .iter()
                .enumerate()
                .map(|(i, f)| egui::pos2(x0 + i as f32 * dx, y(sel(f))))
                .collect();
            p.add(egui::Shape::line(pts, egui::Stroke::new(1.2, color)));
        };
        line(|f| f.0, egui::Color32::from_rgb(230, 230, 230));
        line(|f| f.2, egui::Color32::from_rgb(100, 170, 255));
        line(|f| f.1, egui::Color32::from_rgb(255, 170, 90));
        p.text(
            rect.left_top() + egui::vec2(4.0, 2.0),
            egui::Align2::LEFT_TOP,
            "frame (white)  GPU (blue)  CPU (orange)   lines: 60 fps, 30 fps",
            egui::FontId::monospace(11.0),
            egui::Color32::from_gray(170),
        );
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, eng: &mut Engine) {
        let s = self.frame_stats();
        ui.horizontal(|ui| {
            ui.monospace(format!(
                "frame {:6.2} ms  p95 {:6.2}  max {:6.2}  ({:.0} fps)",
                s.mean,
                s.p95,
                s.max,
                1000.0 / s.mean.max(0.001)
            ));
            ui.checkbox(&mut self.paused, "pause");
        });
        self.graph(ui);
        ui.horizontal_wrapped(|ui| {
            ui.label("GPU passes:");
            if self.passes.is_empty() {
                ui.label(if eng.renderer.ctx.timestamps {
                    "waiting"
                } else {
                    "n/a (no timestamp queries on this GPU)"
                });
            }
            for (name, ms) in &self.passes {
                ui.monospace(format!("{name} {ms:.2}"));
            }
        });
        ui.separator();
        let r = &eng.renderer;
        let st = eng.streamer.stats();
        let pu = &st.pools;
        let frac = |u: (u32, u32, u32)| u.0 as f32 / u.2.max(1) as f32;
        egui::Grid::new("prof_grid").num_columns(4).spacing([16.0, 4.0]).show(ui, |ui| {
            let internal = r.internal_size();
            ui.label("Resolution");
            ui.monospace(format!(
                "{}x{} scale {:.2}{}",
                internal.0,
                internal.1,
                r.fixed_scale.unwrap_or(r.scale),
                if r.fixed_scale.is_some() { " fixed" } else { " auto" }
            ));
            ui.label("Memory");
            ui.monospace(format!(
                "{}  GPU pools {:.0} MB",
                self.mem_mb.map(|m| format!("{m:.0} MB")).unwrap_or("?".into()),
                r.world.bytes() as f64 / 1e6
            ));
            ui.end_row();
            ui.label("Streaming");
            ui.monospace(format!(
                "queue {}  ready {}  {:.0} KB/frame",
                st.queued,
                st.waiting_upload,
                st.uploaded_bytes_frame as f64 / 1024.0
            ));
            ui.label("Near detail");
            ui.monospace(format!("{:.0}% loaded within 24 m", st.level0_coverage_24m * 100.0));
            ui.end_row();
            for (name, u) in [("Bricks", pu.bricks), ("Sectors", pu.sectors), ("Chunks", pu.chunks)] {
                ui.label(name);
                ui.add(egui::ProgressBar::new(frac(u)).show_percentage().desired_width(160.0));
            }
            let mat = pu.mat_blocks.iter().map(|&m| frac(m)).fold(0.0, f32::max);
            ui.label("Materials");
            ui.add(egui::ProgressBar::new(mat).show_percentage().desired_width(160.0));
            ui.end_row();
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label("Debug view");
            egui::ComboBox::from_id_salt("debug_view")
                .selected_text(DEBUG_VIEWS[eng.debug_view as usize])
                .show_ui(ui, |ui| {
                    for (i, name) in DEBUG_VIEWS.iter().enumerate() {
                        ui.selectable_value(&mut eng.debug_view, i as u32, *name);
                    }
                });
            let t = &mut eng.toggles;
            ui.checkbox(&mut t.shadows, "shadows");
            ui.checkbox(&mut t.ao, "AO");
            ui.checkbox(&mut t.temporal, "temporal");
            ui.checkbox(&mut t.beam, "beam");
            ui.checkbox(&mut t.crossfade, "LOD cross-fade");
            let mut fixed = eng.renderer.fixed_scale.is_some();
            if ui.checkbox(&mut fixed, "fixed resolution").changed() {
                let r = &mut eng.renderer;
                r.fixed_scale = if fixed { Some(r.scale) } else { None };
            }
        });
        ui.label(format!("Session edits seen: {} (last #{})", self.edits_seen, self.last_edit_seq));
        ui.weak("Entity, script and network panels arrive with Phase D.");
    }
}
