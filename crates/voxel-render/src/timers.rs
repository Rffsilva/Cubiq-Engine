//! Per-pass GPU timers from timestamp queries.
//!
//! Each frame registers its passes, wraps each in begin/end timestamps,
//! resolves them into a buffer and copies that into one of a ring of
//! readback buffers. Results arrive a frame or two later, without stalls.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

const RING: usize = 3;
/// The pass that places grass, leaves and fur; drawing them follows it.
pub const STRANDS: &str = "strands";
pub const MAX_PASSES: u32 = 16;

#[derive(Clone, Debug, serde::Serialize)]
pub struct PassTiming {
    pub name: &'static str,
    pub ms: f64,
}

struct Slot {
    buffer: wgpu::Buffer,
    // 0 free, 1 waiting for map, 2 mapped and ready.
    state: Arc<AtomicU8>,
    names: Vec<&'static str>,
}

pub struct GpuTimers {
    enabled: bool,
    query_set: Option<wgpu::QuerySet>,
    resolve: Option<wgpu::Buffer>,
    slots: Vec<Slot>,
    current: usize,
    names: Vec<&'static str>,
    period_ns: f64,
    latest: Vec<PassTiming>,
    skipped: bool,
}

impl GpuTimers {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, enabled: bool) -> Self {
        let count = MAX_PASSES * 2;
        let size = count as u64 * 8;
        let (query_set, resolve) = if enabled {
            (
                Some(device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some("pass timers"),
                    ty: wgpu::QueryType::Timestamp,
                    count,
                })),
                Some(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("timer resolve"),
                    size,
                    usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                })),
            )
        } else {
            (None, None)
        };
        let slots = if enabled {
            (0..RING)
                .map(|_| Slot {
                    buffer: device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("timer readback"),
                        size,
                        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }),
                    state: Arc::new(AtomicU8::new(0)),
                    names: Vec::new(),
                })
                .collect()
        } else {
            Vec::new()
        };
        Self {
            enabled,
            query_set,
            resolve,
            slots,
            current: 0,
            names: Vec::new(),
            period_ns: queue.get_timestamp_period() as f64,
            latest: Vec::new(),
            skipped: false,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Start a frame. Returns false (and times nothing) when every readback
    /// slot is still in flight.
    pub fn begin_frame(&mut self) -> bool {
        self.names.clear();
        self.skipped = !self.enabled || self.slots[self.current].state.load(Ordering::Acquire) != 0;
        !self.skipped
    }

    /// Register a pass and get its query index pair.
    pub fn pass(&mut self, name: &'static str) -> Option<u32> {
        if self.skipped || self.names.len() as u32 >= MAX_PASSES {
            return None;
        }
        self.names.push(name);
        Some(self.names.len() as u32 - 1)
    }

    pub fn compute_writes(&self, index: Option<u32>) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        let i = index?;
        Some(wgpu::ComputePassTimestampWrites {
            query_set: self.query_set.as_ref()?,
            beginning_of_pass_write_index: Some(i * 2),
            end_of_pass_write_index: Some(i * 2 + 1),
        })
    }

    pub fn render_writes(&self, index: Option<u32>) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let i = index?;
        Some(wgpu::RenderPassTimestampWrites {
            query_set: self.query_set.as_ref()?,
            beginning_of_pass_write_index: Some(i * 2),
            end_of_pass_write_index: Some(i * 2 + 1),
        })
    }

    /// Resolve this frame's queries. Call after the last pass, before
    /// finishing the encoder.
    pub fn resolve(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if self.skipped || self.names.is_empty() {
            return;
        }
        let (Some(qs), Some(resolve)) = (&self.query_set, &self.resolve) else {
            return;
        };
        let n = self.names.len() as u32 * 2;
        encoder.resolve_query_set(qs, 0..n, resolve, 0);
        let slot = &mut self.slots[self.current];
        encoder.copy_buffer_to_buffer(resolve, 0, &slot.buffer, 0, n as u64 * 8);
        slot.names = self.names.clone();
    }

    /// Start mapping this frame's results. Call after `queue.submit`.
    pub fn after_submit(&mut self) {
        if self.skipped || self.names.is_empty() {
            return;
        }
        let slot = &self.slots[self.current];
        slot.state.store(1, Ordering::Release);
        let state = slot.state.clone();
        let bytes = slot.names.len() as u64 * 16;
        slot.buffer.map_async(wgpu::MapMode::Read, 0..bytes, move |r| {
            state.store(if r.is_ok() { 2 } else { 3 }, Ordering::Release);
        });
        self.current = (self.current + 1) % RING;
    }

    /// Collect any finished results. Call once per frame after polling the
    /// device. Returns true when `latest()` changed.
    pub fn collect(&mut self) -> bool {
        let mut changed = false;
        for slot in &mut self.slots {
            match slot.state.load(Ordering::Acquire) {
                2 => {
                    {
                        let bytes = slot.names.len() as u64 * 16;
                        if let Ok(view) = slot.buffer.get_mapped_range(0..bytes) {
                            let ticks: &[u64] = bytemuck::cast_slice(&view);
                            // A pass whose end is before its start (seen on Apple
                            // GPUs for render passes) is dropped, not wrapped.
                            self.latest = slot
                                .names
                                .iter()
                                .enumerate()
                                .filter_map(|(i, &name)| {
                                    let (a, b) = (ticks[i * 2], ticks[i * 2 + 1]);
                                    (b >= a).then(|| PassTiming {
                                        name,
                                        ms: (b - a) as f64 * self.period_ns / 1e6,
                                    })
                                })
                                .collect();
                            // Render passes cannot be timed on Apple GPUs:
                            // the strands' draw is the gap to the next pass.
                            if let Some(i) = slot.names.iter().position(|n| *n == STRANDS)
                                && i + 1 < slot.names.len()
                                && ticks[i * 2 + 2] >= ticks[i * 2 + 1]
                            {
                                self.latest.push(PassTiming {
                                    name: "strand draw",
                                    ms: (ticks[i * 2 + 2] - ticks[i * 2 + 1]) as f64 * self.period_ns / 1e6,
                                });
                            }
                            changed = true;
                        }
                    }
                    slot.buffer.unmap();
                    slot.state.store(0, Ordering::Release);
                }
                3 => slot.state.store(0, Ordering::Release),
                _ => {}
            }
        }
        changed
    }

    pub fn latest(&self) -> &[PassTiming] {
        &self.latest
    }

    pub fn period_ns(&self) -> f64 {
        self.period_ns
    }
}
