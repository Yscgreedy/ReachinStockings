//! Local calibration bridge. Input is a sequence of pairs of planar edge
//! vectors, divided by the corresponding relaxed edge lengths (LE f32).
use glam::{Vec2, Vec3};
use reachin_core::strain::Reference;
use reachin_geometry::strain::triangle;
use std::io::{self, Read, Write};

fn main() -> io::Result<()> {
    let reference = Reference {
        metres: [1.; 2],
        frequency: [1.; 2],
    };
    let uv = [Vec2::ZERO, Vec2::X, Vec2::Y];
    let mut input = Vec::new();
    io::stdin().read_to_end(&mut input)?;
    let (rows, tail) = input.as_chunks::<16>();
    if !tail.is_empty() || rows.is_empty() {
        return Err(io::Error::other("Expected complete pairs of 2D edges"));
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    for row in rows {
        let [x, y, z, w] = row
            .as_chunks::<4>()
            .0
            .first_chunk::<4>()
            .unwrap()
            .map(f32::from_le_bytes);
        let points = [Vec3::ZERO, Vec3::new(x, y, 0.), Vec3::new(z, w, 0.)];
        let s =
            triangle(points, uv, reference).ok_or_else(|| io::Error::other("Degenerate input"))?;
        for v in [s.hoop, s.axial, s.shear, s.area] {
            out.write_all(&v.to_le_bytes())?;
        }
    }
    out.flush()
}
