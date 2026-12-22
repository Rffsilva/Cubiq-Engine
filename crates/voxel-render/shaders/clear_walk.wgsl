// What a ray gathers on its way through see-through voxels (media.wgsl).
// Prepended to world.wgsl for the passes whose rays pass through them
// (shaders::through_world): shadow, the light cache update and clear. The
// other passes keep the plain walk, which stops at every voxel, so they
// pay nothing.

// The last ray's account (trace() starts it afresh): light let through,
// the colour the media themselves add (times the light on them), and
// whether any of it was liquid.
var<private> cl_through: vec3<f32>;
var<private> cl_body: vec3<f32>;
var<private> cl_wet: bool;
// Medium the ray is in (0: none) and where it entered.
var<private> cl_mat: u32;
var<private> cl_enter: f32;

fn clear_start() {
    cl_through = vec3<f32>(1.0);
    cl_body = vec3<f32>(0.0);
    cl_wet = false;
    cl_mat = 0u;
    cl_enter = 0.0;
}

fn clear_add(m: vec4<f32>, through: vec3<f32>) {
    cl_body += cl_through * (vec3<f32>(1.0) - through) * m.xyz;
    cl_through *= through;
}

// The ray is in material `mat` (0: air) from distance t on.
fn clear_enter(mat: u32, t: f32) {
    if (mat == cl_mat) {
        return;
    }
    if (cl_mat != 0u) {
        let m = mat_table[cl_mat].base;
        if ((bitcast<u32>(m.w) & MAT_LIQUID) != 0u) {
            clear_add(m, liquid_pass(m, t - cl_enter));
            cl_wet = true;
        }
    }
    cl_mat = mat;
    cl_enter = t;
    if (mat != 0u) {
        let m = mat_table[mat].base;
        if ((bitcast<u32>(m.w) & MAT_LIQUID) == 0u) {
            clear_add(m, pane_pass(m));
        }
    }
}

// One number for a coloured share of light (shadows are grey).
fn clear_grey(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.3, 0.5, 0.2));
}
