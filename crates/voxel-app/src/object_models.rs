//! Voxel models drawn as moving objects (props, debris, figure parts):
//! renderer ids and uploads, shared by the editor's viewport and the
//! headless renderer the MCP server draws with.

use glam::IVec3;
use voxel_render::ObjectsGpu;

/// The renderer id of a model, from its content hash: the same voxels get
/// the same id in every renderer.
pub fn model_id(hash: &str) -> u64 {
    match u64::from_str_radix(&hash[..16.min(hash.len())], 16) {
        Ok(id) => id,
        // Not hex: any stable mix of the bytes (FNV-1a).
        Err(_) => hash
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)),
    }
}

/// [`upload`], but a model a full pool has no room for goes in without its
/// finest sizes. Answers how many were left out.
pub fn upload_what_fits(objects: &mut ObjectsGpu, queue: &wgpu::Queue, id: u64, size: IVec3, voxels: &[u16]) -> Result<u32, String> {
    if objects.has_model(id) {
        return Ok(0);
    }
    objects.set_model_that_fits(queue, id, size, voxels)
}

/// Upload a model under `id` unless the renderer already has it.
pub fn upload(objects: &mut ObjectsGpu, queue: &wgpu::Queue, id: u64, size: IVec3, voxels: &[u16]) -> Result<(), String> {
    if objects.has_model(id) {
        return Ok(());
    }
    objects.set_model(queue, id, size, voxels)
}
