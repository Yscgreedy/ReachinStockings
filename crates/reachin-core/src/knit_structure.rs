//! Opt-in structural repeats. The legacy knit texture is independent.
pub mod local;
mod swatch;
pub use swatch::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boundary {
    Finite,
    Periodic,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bed {
    Front,
    Back,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Knit,
    Purl,
    Tuck,
    Miss,
    Transfer,
    Cable,
    Interlock,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pattern {
    Jersey,
    Rib1,
    Rib2,
    TuckMesh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Needle {
    pub bed: Bed,
    pub op: Operation,
}

#[derive(Debug, Clone)]
pub struct Chart {
    pub wales: usize,
    pub boundary: Boundary,
    /// Course-major, one needle per wale. A miss carries yarn as a float.
    pub needles: Vec<Needle>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Graph {
    /// Needle indices in yarn order, including carried floats.
    pub next: Vec<Option<usize>>,
    /// (held loop, consuming stitch), including all accumulated tucks.
    pub links: Vec<(usize, usize)>,
    pub components: usize,
}

impl Chart {
    pub fn repeat(
        pattern: Pattern,
        wales: usize,
        courses: usize,
        boundary: Boundary,
    ) -> Result<Self, String> {
        if wales == 0 || courses == 0 || wales.saturating_mul(courses) > 4096 {
            return Err("expected 1..4096 sample needles".into());
        }
        let period = match pattern {
            Pattern::Jersey => 1,
            Pattern::Rib1 => 2,
            _ => 4,
        };
        if boundary == Boundary::Periodic
            && (!wales.is_multiple_of(period)
                || (pattern == Pattern::TuckMesh && !courses.is_multiple_of(4)))
        {
            return Err("incomplete periodic repeat".into());
        }
        let needles = (0..wales * courses)
            .map(|i| {
                let (x, y) = (i % wales, i / wales);
                let back = match pattern {
                    Pattern::Rib1 => x % 2 == 1,
                    Pattern::Rib2 => x % 4 >= 2,
                    _ => false,
                };
                if back {
                    return Needle {
                        bed: Bed::Back,
                        op: Operation::Purl,
                    };
                }
                let op = if pattern == Pattern::TuckMesh
                    && y % 2 == 1
                    && (boundary == Boundary::Periodic || y + 1 < courses)
                {
                    match (x + y - 1) % 4 {
                        0 => Operation::Tuck,
                        1 => Operation::Miss,
                        _ => Operation::Knit,
                    }
                } else {
                    Operation::Knit
                };
                Needle {
                    bed: Bed::Front,
                    op,
                }
            })
            .collect();
        let chart = Self {
            wales,
            boundary,
            needles,
        };
        chart.validate()?;
        Ok(chart)
    }

    pub fn validate(&self) -> Result<Graph, String> {
        use Operation::*;
        let n = self.needles.len();
        let w = self.wales;
        if w == 0 || n == 0 || n > 4096 || !n.is_multiple_of(w) {
            return Err("invalid chart dimensions".into());
        }
        let h = n / w;
        let wrap = self.boundary == Boundary::Periodic;
        let mut next = Vec::with_capacity(n);
        for (i, needle) in self.needles.iter().enumerate() {
            match (needle.op, needle.bed) {
                (Transfer | Cable | Interlock, _) => {
                    return Err(format!("unsupported {:?} at {i}", needle.op));
                }
                (Knit, Bed::Back) | (Purl, Bed::Front) => return Err(format!("wrong bed at {i}")),
                _ => (),
            }
            next.push(if i % w + 1 < w {
                Some(i + 1)
            } else if wrap {
                Some(i + 1 - w)
            } else {
                None
            });
        }
        for (y, row) in self.needles.chunks(w).enumerate() {
            if row.iter().all(|v| v.op == Miss) {
                return Err(format!("unanchored float course {y}"));
            }
        }
        let mut links = Vec::new();
        for x in 0..w {
            let formed = |y: usize| matches!(self.needles[y * w + x].op, Knit | Purl);
            let Some(first) = (0..h).find(|&y| formed(y)) else {
                return Err(format!("dangling wale {x}"));
            };
            if !wrap && first != 0 {
                return Err(format!("missing cast-on at {x}"));
            }
            let mut held = vec![first * w + x];
            for k in 1..if wrap { h + 1 } else { h } {
                let i = ((first + k) % h) * w + x;
                let needle = self.needles[i];
                if needle.op == Miss {
                    continue;
                }
                if needle.bed != self.needles[held[0]].bed {
                    return Err(format!("unsupported bed transfer at {i}"));
                }
                if needle.op != Tuck {
                    links.extend(held.drain(..).map(|j| (j, i)))
                }
                held.push(i);
            }
            if held.len() != 1 {
                return Err(format!("dangling tuck at {x}"));
            }
        }
        // Each course is already a connected yarn chain. Flood across loop links.
        let mut neighbors = vec![vec![]; h];
        for &(a, b) in &links {
            neighbors[a / w].push(b / w);
            neighbors[b / w].push(a / w)
        }
        let mut visited = vec![false; h];
        let mut components = 0;
        for y in 0..h {
            if visited[y] {
                continue;
            }
            components += 1;
            let mut stack = vec![y];
            while let Some(j) = stack.pop() {
                if !visited[j] {
                    visited[j] = true;
                    stack.extend(&neighbors[j])
                }
            }
        }
        Ok(Graph {
            next,
            links,
            components,
        })
    }
}
