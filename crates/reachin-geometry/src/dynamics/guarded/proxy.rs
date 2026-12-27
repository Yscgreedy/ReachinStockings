use super::*;

/// Same indices and weights as the source. Only the bind positions of
/// vertices on unresolved pairs can move. Never mutate the rendered body.
pub(super) struct Proxy {
    bind: Vec<Vec3>,
    limit: f64,
    pub max_move_m: f64,
}

fn face(i: usize, t: [u32; 3], start: [DVec3; 3], end: [DVec3; 3], pad: f64) -> Face {
    Face {
        id: Id {
            piece_id: 0,
            primitive_id: i as u32,
        },
        surface: Surface::Body,
        physical_vertex_id: t,
        start,
        end,
        hard_m: pad,
        activation_m: pad,
    }
}

impl Proxy {
    pub fn build(body: &GeneratedMesh, limit: f64) -> Result<Self, String> {
        if !(0. ..=0.003).contains(&limit) || !super::super::is_closed_outward_body(body) {
            return Err("invalid repair limit or open/inward body".into());
        }
        let source: Vec<_> = body
            .vertices
            .iter()
            .map(|v| Vec3::from(v.position))
            .collect();
        let mut bind = source.clone();
        let tris = body.indices.as_chunks::<3>().0;
        for pass in 0..=2 {
            let max_move_m = bind
                .iter()
                .zip(&source)
                .map(|(a, b)| a.as_dvec3().distance(b.as_dvec3()))
                .fold(0., f64::max);
            if max_move_m > limit {
                return Err(format!(
                    "body repair {max_move_m} m exceeds budget {limit} m"
                ));
            }
            let faces: Vec<_> = tris
                .iter()
                .enumerate()
                .map(|(i, &t)| {
                    let x = t.map(|id| bind[id as usize].as_dvec3());
                    face(i, t, x, x, 0.)
                })
                .collect();
            let report = contact::certify(&faces);
            if report.verdict == Verdict::CertifiedClear {
                return Ok(Self {
                    bind,
                    limit,
                    max_move_m,
                });
            }
            let mut marked = vec![false; bind.len()];
            for c in report
                .candidates
                .iter()
                .filter(|c| c.verdict != Verdict::CertifiedClear)
            {
                for id in c.ids {
                    for v in tris[id.primitive_id as usize] {
                        marked[v as usize] = true;
                    }
                }
            }
            if pass == 2 || limit == 0. || !marked.contains(&true) {
                let first = report
                    .candidates
                    .iter()
                    .find(|c| c.verdict != Verdict::CertifiedClear);
                return Err(format!(
                    "body shell unresolved after {pass} passes: {first:?}"
                ));
            }
            let mut sums = vec![(DVec3::ZERO, 0.); bind.len()];
            for &[a, b, c] in tris {
                for (i, j) in [(a, b), (b, c), (c, a)] {
                    let (s, n) = &mut sums[i as usize];
                    *s += bind[j as usize].as_dvec3();
                    *n += 1.;
                }
            }
            for (i, (sum, n)) in sums.into_iter().enumerate() {
                if marked[i] {
                    bind[i] = bind[i].as_dvec3().lerp(sum / n, 0.4).as_vec3();
                }
            }
        }
        unreachable!()
    }

    pub fn faces(
        &self,
        a: &LocalDynamicSolver,
        b: &LocalDynamicSolver,
        air: f64,
    ) -> Result<Vec<Face>, String> {
        let posed = |s: &LocalDynamicSolver| {
            let mats = palette_mat4s(&s.last_palette);
            self.bind
                .iter()
                .zip(&s.body_verts)
                .map(|(&p, v)| {
                    let q = skin_point(p, &v.joints, &v.weights, &mats).as_dvec3();
                    (q, q.distance(v.curr_pos.as_dvec3()))
                })
                .collect::<Vec<_>>()
        };
        let (old, new) = (posed(a), posed(b));
        self.assemble(&a.body_template, &old, &new, air)
    }

    pub fn static_faces(&self, body: &GeneratedMesh, air: f64) -> Result<Vec<Face>, String> {
        let points = self
            .bind
            .iter()
            .zip(&body.vertices)
            .map(|(p, v)| {
                let q = p.as_dvec3();
                (q, q.distance(Vec3::from(v.position).as_dvec3()))
            })
            .collect::<Vec<_>>();
        self.assemble(body, &points, &points, air)
    }

    /// Same repaired bind, same source weights and prescribed palettes as
    /// the actual posed source corners. Never re-repair at a new endpoint.
    pub fn source_sweep(
        &self,
        body: &GeneratedMesh,
        a: &GeneratedMesh,
        b: &GeneratedMesh,
        old: Option<&[glam::Mat4; 16]>,
        new: &[glam::Mat4; 16],
        air: f64,
    ) -> Result<Vec<Face>, String> {
        let points = |posed: &GeneratedMesh, mats: Option<&[glam::Mat4; 16]>| {
            self.bind
                .iter()
                .zip(&body.vertices)
                .zip(&posed.vertices)
                .map(|((&p, v), q)| {
                    let x = mats
                        .map_or(p, |m| skin_point(p, &v.joints, &v.weights, m))
                        .as_dvec3();
                    (x, x.distance(Vec3::from(q.position).as_dvec3()))
                })
                .collect::<Vec<_>>()
        };
        if a.vertices.len() != self.bind.len()
            || b.vertices.len() != self.bind.len()
            || body.vertices.len() != self.bind.len()
            || a.indices != body.indices
            || b.indices != body.indices
        {
            return Err("changed replay body topology".into());
        }
        self.assemble(body, &points(a, old), &points(b, Some(new)), air)
    }

    fn assemble(
        &self,
        body: &GeneratedMesh,
        old: &[(DVec3, f64)],
        new: &[(DVec3, f64)],
        air: f64,
    ) -> Result<Vec<Face>, String> {
        body.indices
            .as_chunks::<3>()
            .0
            .iter()
            .enumerate()
            .map(|(i, &t)| {
                // Every original point differs from its proxy by a convex
                // combination of the six corner errors over a linear sweep.
                let mut bound = 0_f64;
                for j in t {
                    for error in [old[j as usize].1, new[j as usize].1] {
                        if !error.is_finite() || error > self.limit {
                            return Err(format!("body face {i} exceeds repair budget"));
                        }
                        bound = bound.max(error);
                    }
                }
                Ok(face(
                    i,
                    t,
                    t.map(|j| old[j as usize].0),
                    t.map(|j| new[j as usize].0),
                    bound + air,
                ))
            })
            .collect()
    }
}
