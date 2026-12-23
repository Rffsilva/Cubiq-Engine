// The walk of a camera that is itself inside something see-through (under
// water): rays pass through that one material until they leave it, then see
// as usual. Prepended to world.wgsl for the "primary submerged" pipeline
// (shaders::primary_submerged). `cl_exit` is where the ray left the
// medium; shade and clear dim what lies beyond by that much of it.

var<private> cl_mat: u32;
var<private> cl_open: bool;
var<private> cl_exit: f32;

fn clear_start() {
    cl_mat = 0u;
    cl_open = true;
    cl_exit = MISS_T;
}

fn medium_pass(mat: u32) -> bool {
    if (cl_open && cl_mat == 0u && is_clear(mat)) {
        cl_mat = mat;
    }
    return cl_open && mat == cl_mat;
}

fn medium_leave(t: f32) {
    if (cl_open) {
        cl_open = false;
        cl_exit = t;
    }
}
