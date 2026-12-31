//! Local affine differential of one exact generated triangle against its
//! named, replayed stitch chart. No path or region-scale estimate.

use super::{CHART_TOL, Package, Point};
use glam::DVec3;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(super) const MAX_TRIANGLES: usize = 256;
const MIN_RELATIVE_AREA: f64 = 1e-10;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Selection {
    pub(super) output_triangle: u32,
    source_triangle: u32,
    source_vertices: [u32; 3],
}

#[derive(Debug, Serialize)]
struct Gradient {
    // Order: increasing lifted U (circumferential), increasing V (axial).
    columns_m_per_m: [[f64; 3]; 2],
    circumferential_stretch: f64,
    axial_stretch: f64,
    shear_cos: f64,
    area_ratio: f64,
    chart_winding: &'static str,
}

pub(super) fn chart_edges(points: &[Point; 3], circumference_mm: f64, length_mm: f64)
    -> Result<[[f64; 2]; 2], String>
{
    let [o, a, b] = points;
    let u = [o.lifted_delta(a), o.lifted_delta(b)];
    // A single explicitly lifted seam crossing is supported. A cell whose
    // vertices span a full turn aliases material phase at opposite endpoints.
    let lo = 0.0f64.min(u[0]).min(u[1]);
    let hi = 0.0f64.max(u[0]).max(u[1]);
    if !u.into_iter().all(f64::is_finite) || hi - lo >= 1.0 - CHART_TOL {
        return Err("chart gradient requires an unambiguous sub-turn lifted triangle".into());
    }
    let chart = &o.sample.reference.address.course;
    let courses = f64::from(o.sample.reference.address.course_count);
    let delta_v = |p: &Point| {
        let other = &p.sample.reference.address.course;
        ((i64::from(other.index) - i64::from(chart.index)) as f64
            + (other.fraction - chart.fraction)) / courses
    };
    let u_m = circumference_mm * 0.001;
    let v_m = length_mm * 0.001;
    Ok([[u[0] * u_m, delta_v(a) * v_m], [u[1] * u_m, delta_v(b) * v_m]])
}

fn affine(rest: [[f64; 2]; 2], posed: [DVec3; 2]) -> Result<Gradient, String> {
    if !rest.iter().flatten().all(|value| value.is_finite()) {
        return Err("nonfinite relaxed chart edges".into());
    }
    let scale = rest.iter().flatten().fold(0.0f64, |s, x| s.max(x.abs()));
    if !scale.is_normal() {
        return Err("degenerate or unrepresentable relaxed chart triangle".into());
    }
    let [[u1, v1], [u2, v2]] = rest.map(|edge| edge.map(|coord| coord / scale));
    let det = u1 * v2 - v1 * u2;
    if det.abs() <= MIN_RELATIVE_AREA {
        return Err("degenerate relaxed chart triangle".into());
    }
    let [p1, p2] = posed;
    let length = p1.length().max(p2.length()).max((p2 - p1).length());
    if !p1.is_finite() || !p2.is_finite() || !length.is_normal()
        || (p1 / length).cross(p2 / length).length() <= MIN_RELATIVE_AREA
    {
        return Err("degenerate or unrepresentable generated triangle".into());
    }
    let u = ((p1 * v2 - p2 * v1) / det) / scale;
    let v = ((p2 * u1 - p1 * u2) / det) / scale;
    let (su, sv) = (u.length(), v.length());
    if !su.is_normal() || !sv.is_normal() {
        return Err("unrepresentable chart gradient stretches".into());
    }
    let (ud, vd) = (u / su, v / sv);
    let cosine = ud.dot(vd);
    let sine = ud.cross(vd).length();
    let area_ratio = su * (sv * sine);
    if !cosine.is_finite() || sine <= MIN_RELATIVE_AREA || !area_ratio.is_normal() {
        return Err("unrepresentable chart gradient shear or area".into());
    }
    Ok(Gradient {
        columns_m_per_m: [u.to_array(), v.to_array()],
        circumferential_stretch: su,
        axial_stretch: sv,
        shear_cos: cosine.clamp(-1., 1.),
        area_ratio,
        chart_winding: if det > 0. { "positive" } else { "negative" },
    })
}

pub(super) fn observe(package: &Package, selection: &Selection) -> Result<Value, String> {
    let ordinal = selection.output_triangle;
    let stored = package.triangles.get(&ordinal).ok_or("unmapped chart gradient output triangle")?;
    if selection.source_triangle != stored.source_triangle || selection.source_vertices != stored.source_vertices {
        return Err("chart gradient source triangle or ordered vertices mismatch".into());
    }
    let points = [package.corner(ordinal, 0)?, package.corner(ordinal, 1)?, package.corner(ordinal, 2)?];
    if points[0].same_point(&points[1]) || points[0].same_point(&points[2]) || points[1].same_point(&points[2]) {
        return Err("chart gradient repeats a source/output point".into());
    }
    let chart = package.map.checked_chart();
    let dimensions = chart.rest().dimensions;
    let rest = chart_edges(&points, dimensions.circumference_mm, dimensions.length_mm)?;
    let [o, a, b] = points.each_ref().map(Point::pos);
    let gradient = affine(rest, [a - o, b - o])?;
    Ok(json!({
        "chart": chart.identity(),
        "output_triangle": ordinal,
        "source_triangle": stored.source_triangle,
        "source_vertices": stored.source_vertices,
        "corners": points.each_ref().map(Point::receipt),
        "reference_edges_m": rest,
        "gradient": gradient,
        "scope": "local_generated_lod0_bind_triangle_relative_to_authored_nominal_chart"
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-12, "{actual} vs {expected}");
    }

    #[test]
    fn chart_gradient_rotation_scale_shear_and_order() {
        let rest = [[0.004, 0.002], [-0.001, 0.006]];
        let u = DVec3::new(0., 0.6, 0.8);
        let v = DVec3::new(1., 0., 0.);
        let map = |u: DVec3, v: DVec3| rest.map(|[x, y]| u * x + v * y);
        let rotated = affine(rest, map(u, v)).unwrap();
        near(rotated.circumferential_stretch, 1.);
        near(rotated.axial_stretch, 1.);
        near(rotated.shear_cos, 0.);
        near(rotated.area_ratio, 1.);
        let scaled = affine(rest, map(u * 2., v * 3.)).unwrap();
        near(scaled.circumferential_stretch, 2.);
        near(scaled.axial_stretch, 3.);
        near(scaled.area_ratio, 6.);
        let shear = affine(rest, map(u, v - u * 0.5)).unwrap();
        near(shear.axial_stretch, 1.25f64.sqrt());
        near(shear.shear_cos, -0.5 / 1.25f64.sqrt());
        near(shear.area_ratio, 1.);
        let [p1, p2] = map(u, v);
        let reversed = affine([rest[1], rest[0]], [p2, p1]).unwrap();
        assert_eq!(rotated.chart_winding, "positive");
        assert_eq!(reversed.chart_winding, "negative");
        for col in 0..2 {
            for axis in 0..3 {
                near(rotated.columns_m_per_m[col][axis], reversed.columns_m_per_m[col][axis]);
            }
        }
    }

    #[test]
    fn chart_gradient_refuses_degenerate_nonfinite_inputs() {
        assert!(affine([[1., 0.], [2., 1e-14]], [DVec3::X, DVec3::Y]).is_err());
        assert!(affine([[1., 0.], [0., 1.]], [DVec3::X, DVec3::X]).is_err());
        assert!(affine([[1., 0.], [f64::NAN, 1.]], [DVec3::X, DVec3::Y]).is_err());
    }
}
