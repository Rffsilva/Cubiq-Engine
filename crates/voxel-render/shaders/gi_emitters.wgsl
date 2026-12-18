// Emitter list (gi.wgsl): one workgroup walks the emitter table, forgets
// cells not seen for GI_EMIT_EVICT_FRAMES and writes the dense list the
// next frame's update samples from.

// Unused here, but gi.wgsl's helpers read it.
@group(1) @binding(0) var<uniform> light: Light;

var<workgroup> count: atomic<u32>;

@compute @workgroup_size(256, 1, 1)
fn main(@builtin(local_invocation_index) li: u32) {
    let now = frame.frame_index & 0xffffffu;
    for (var s = li; s < GI_EMIT_SLOTS; s += 256u) {
        if (atomicLoad(&emit_keys[s]) == 0u) {
            continue;
        }
        let seen = emit_meta[s] >> 8u;
        if (((now - seen) & 0xffffffu) > GI_EMIT_EVICT_FRAMES) {
            atomicStore(&emit_keys[s], 0u);
            continue;
        }
        let i = atomicAdd(&count, 1u);
        if (i < GI_EMIT_LIST) {
            emit_list[1u + i] = s;
        }
    }
    workgroupBarrier();
    if (li == 0u) {
        emit_list[0] = min(atomicLoad(&count), GI_EMIT_LIST);
    }
}
