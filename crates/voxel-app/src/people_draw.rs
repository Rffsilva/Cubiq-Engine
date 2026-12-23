//! Hands smooth people to the renderer: uploads what it lacks, forgets what
//! was not seen for long.

use voxel_api::people::ScenePerson;
use voxel_render::Renderer;
use voxel_render::smooth::SmoothFigure;

/// Draw these people from now on. `meshes`: what is on the GPU, oldest
/// first; kept by the caller from one call to the next.
pub fn show(r: &mut Renderer, people: &[ScenePerson], meshes: &mut Vec<u64>) {
    let figures = people
        .iter()
        .map(|p| {
            for q in &p.pictures {
                if !r.smooth.has_picture(q.key)
                    && let Err(e) = r.smooth.set_picture(&r.ctx, q.key, q.is.size, &q.is.rgba, q.is.colour)
                {
                    log::warn!("a person's picture: {e}");
                }
            }
            for m in &p.meshes {
                if !r.smooth.has_mesh(m.key)
                    && let Err(e) = r.smooth.set_mesh(&r.ctx, m.key, &m.is)
                {
                    log::warn!("a person's mesh: {e}");
                }
                if !meshes.contains(&m.key) {
                    meshes.push(m.key);
                }
            }
            SmoothFigure {
                meshes: p.meshes.iter().map(|m| m.key).collect(),
                place: p.place,
                joints: p.joints.clone(),
                rods: p.rods.clone(),
                ball: p.ball,
            }
        })
        .collect();
    r.smooth.set_figures(figures);
    // Cloth of a film is a new mesh each moment: only the last few stay.
    let mut i = 0;
    while meshes.len() > 64 && i < meshes.len() {
        let old = meshes[i];
        if people.iter().flat_map(|p| &p.meshes).any(|m| m.key == old) {
            i += 1;
        } else {
            meshes.remove(i);
            r.smooth.remove_mesh(old);
        }
    }
}
