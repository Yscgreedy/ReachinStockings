//! One physical upload source per tick, shared by both sides of an HDR fade.
use super::{GpuVertex, MeshBuffers, ShellLevel, knit};
use reachin_geometry::{GeneratedMesh, render_binding::shell::ShellBindings};

pub(super) fn vertices(mesh: &GeneratedMesh, gaps: &[f32]) -> Vec<GpuVertex> {
    let metrics = reachin_geometry::strain::vertex_metrics(&mesh.vertices, &mesh.indices);
    mesh.vertices
        .iter()
        .zip(metrics)
        .zip(gaps)
        .map(|((vertex, metric), &gap)| GpuVertex {
            metric,
            gap,
            ..GpuVertex::from(vertex)
        })
        .collect()
}

pub(super) fn upload(
    queue: &wgpu::Queue,
    target: &MeshBuffers,
    stream: Option<&knit::KnitStream>,
    physical: &[GpuVertex],
    bindings: &ShellBindings,
    draw: &GeneratedMesh,
    level: ShellLevel,
) {
    // select_shell has already rejected unavailable budgets. Gather before
    // expanding chart seams, which are in the destination's index space.
    let Some(roots) = bindings.roots(level).expect("selected shell must be bound") else {
        knit::write_vertices(stream, queue, &target.vertex, physical);
        return;
    };
    let mapped: Vec<_> = draw
        .vertices
        .iter()
        .zip(roots)
        .map(|(v, &src)| {
            let p = physical[src as usize];
            GpuVertex {
                position: p.position,
                normal: p.normal,
                tangent: p.tangent,
                metric: p.metric,
                gap: p.gap,
                ..GpuVertex::from(v)
            }
        })
        .collect();
    knit::write_vertices(stream, queue, &target.vertex, &mapped);
}
