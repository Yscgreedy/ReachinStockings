//! Follow the center frame's rest-space points into both adjacent frames.
//! This fixed-LOD test uses the interpolated undeformed vertex position as
//! a material label. No brightness signal is used to estimate displacement.
use glam::{Vec2, Vec3};
type Frame = Vec<[f32; 3]>;

fn sample(target: Vec3, rest: &Frame, light: &Frame, size: usize, p: usize) -> Option<(Vec2, f32)> {
    let mut uv = Vec2::new((p % size) as f32, (p / size) as f32);
    let origin = uv;
    for step in 0..4 {
        if uv.min_element() < 0. || uv.max_element() >= (size - 1) as f32 {
            return None;
        }
        let i = uv.y as usize * size + uv.x as usize;
        let ids = [i, i + 1, i + size, i + size + 1];
        if ids.iter().any(|&k| light[k][2] >= 0.) {
            return None;
        }
        let [a, b, c, d] = ids.map(|k| Vec3::from(rest[k]));
        let Vec2 { x, y } = uv.fract();
        let dx = (b - a).lerp(d - c, y);
        let dy = (c - a).lerp(d - b, x);
        let normal = dx.cross(dy);
        let det = normal.length_squared();
        // Avoid silhouette discontinuities, occlusions and ill-conditioned grazing views.
        if dx.length().max(dy.length()) > 0.002
            || det < 0.01 * dx.length_squared() * dy.length_squared()
            || det == 0.
        {
            return None;
        }
        let residual = target - a.lerp(b, x).lerp(c.lerp(d, x), y);
        let delta = Vec2::new(
            residual.cross(dy).dot(normal),
            dx.cross(residual).dot(normal),
        ) / det;
        if step == 3 {
            let travel = origin.distance(uv);
            if delta.length() > 0.1 || residual.length() > 0.00004 || travel > 8. {
                return None;
            }
            let [a, b, c, d] = ids.map(|k| Vec3::from(light[k]).truncate());
            return Some((a.lerp(b, x).lerp(c.lerp(d, x), y), travel));
        }
        uv += delta;
    }
    None
}

pub(super) fn measure(zone: &str, positions: &[Frame], images: &[Frame], size: usize) -> [f64; 2] {
    let mut total = [0f64; 2];
    let mut n = 0;
    let mut eligible = 0;
    let mut displacement = 0.;
    for (pos, light) in positions.windows(3).zip(images.windows(3)) {
        for (p, &center) in light[1].iter().enumerate().step_by(3) {
            if center[2] >= 0. {
                continue;
            }
            eligible += 1;
            let rest = Vec3::from(pos[1][p]);
            let Some((a, u)) = sample(rest, &pos[0], &light[0], size, p) else {
                continue;
            };
            let Some((b, v)) = sample(rest, &pos[2], &light[2], size, p) else {
                continue;
            };
            n += 1;
            displacement += f64::from(u + v) * 0.5;
            for j in 0..2 {
                total[j] += f64::from((a[j] + b[j] - 2. * center[j]).abs());
            }
        }
    }
    assert!(n > 1000 && n * 2 > eligible);
    let travel = displacement / n as f64;
    let score = total.map(|v| v / n as f64);
    eprintln!("{zone} reprojected={n}/{eligible} travel={travel:.4}px spec/beauty={score:.8?}");
    assert!(travel.is_finite() && travel > 0.05 && score.iter().all(|v| v.is_finite()));
    score
}
