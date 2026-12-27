use super::{Edge, Tri};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn rings(edges: &[Edge]) -> Result<Vec<Vec<u32>>, &'static str> {
    let mut forward = BTreeMap::new();
    let mut incoming = BTreeSet::new();
    for &[a, b] in edges {
        if a == b || forward.insert(a, b).is_some() || !incoming.insert(b) {
            return Err("nonmanifold boundary");
        }
    }
    if forward.keys().copied().collect::<BTreeSet<_>>() != incoming {
        return Err("open boundary path");
    }
    let mut out = Vec::new();
    while let Some((&start, _)) = forward.first_key_value() {
        let mut loop_ = vec![start];
        let mut next = forward.remove(&start).unwrap();
        while next != start {
            loop_.push(next);
            next = forward.remove(&next).ok_or("broken boundary cycle")?;
        }
        if loop_.len() < 3 {
            return Err("short boundary cycle");
        }
        out.push(loop_);
    }
    Ok(out)
}

pub(super) fn boundary(faces: &[Tri]) -> Result<Vec<Edge>, &'static str> {
    let mut counts: BTreeMap<Edge, Vec<Edge>> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for &t in faces {
        let mut sorted = t;
        sorted.sort_unstable();
        if sorted[0] == sorted[1] || sorted[1] == sorted[2] || !seen.insert(sorted) {
            return Err("duplicate face or vertex");
        }
        for [a, b] in [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]] {
            let k = [a.min(b), a.max(b)];
            let entry = counts.entry(k).or_default();
            if !entry.is_empty() && entry.as_slice() != [[b, a]] {
                return Err("nonmanifold or reversed patch edge");
            }
            entry.push([a, b]);
        }
    }
    Ok(counts
        .into_values()
        .filter_map(|v| if v.len() == 1 { Some(v[0]) } else { None })
        .collect())
}

// A single cyclic fan per interior vertex or one path (with the exact two
// boundary neighbors) at rim vertices. Edge manifoldness alone is insufficient.
pub(super) fn manifold_fans(faces: &[Tri], rim: &[Edge]) -> bool {
    let mut boundary_neighbors = BTreeMap::<u32, BTreeSet<u32>>::new();
    for &[a, b] in rim {
        boundary_neighbors.entry(a).or_default().insert(b);
        boundary_neighbors.entry(b).or_default().insert(a);
    }
    let mut links = BTreeMap::<u32, BTreeSet<Edge>>::new();
    for &t in faces {
        for i in 0..3 {
            let [a, b] = [t[(i + 1) % 3], t[(i + 2) % 3]];
            if !links.entry(t[i]).or_default().insert([a.min(b), a.max(b)]) {
                return false;
            }
        }
    }
    for (v, edges) in links {
        let mut graph = BTreeMap::<u32, Vec<u32>>::new();
        for [a, b] in edges {
            graph.entry(a).or_default().push(b);
            graph.entry(b).or_default().push(a);
        }
        if graph.values().any(|n| n.len() > 2 || n.is_empty()) {
            return false;
        }
        let endpoints: BTreeSet<_> = graph
            .iter()
            .filter(|(_, n)| n.len() == 1)
            .map(|(&v, _)| v)
            .collect();
        if let Some(expected) = boundary_neighbors.get(&v) {
            if endpoints != *expected || endpoints.len() != 2 {
                return false;
            }
        } else if !endpoints.is_empty() {
            return false;
        }
        let Some((&seed, _)) = graph.first_key_value() else {
            return false;
        };
        let mut todo = vec![seed];
        while let Some(x) = todo.pop() {
            if let Some(n) = graph.remove(&x) {
                todo.extend(n);
            }
        }
        if !graph.is_empty() {
            return false;
        }
    }
    true
}

pub(super) fn components(faces: &[Tri]) -> usize {
    let mut uses = BTreeMap::<Edge, Vec<usize>>::new();
    for (i, &t) in faces.iter().enumerate() {
        for [a, b] in [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]] {
            uses.entry([a.min(b), a.max(b)]).or_default().push(i);
        }
    }
    let mut neighbors = vec![Vec::new(); faces.len()];
    for use_ in uses.into_values() {
        if let [a, b] = use_[..] {
            neighbors[a].push(b);
            neighbors[b].push(a);
        }
    }
    let mut unseen: BTreeSet<_> = (0..faces.len()).collect();
    let mut n = 0;
    while let Some(seed) = unseen.pop_first() {
        n += 1;
        let mut stack = vec![seed];
        while let Some(i) = stack.pop() {
            for &j in &neighbors[i] {
                if unseen.remove(&j) {
                    stack.push(j);
                }
            }
        }
    }
    n
}

pub(super) fn patch_components(faces: &[Tri], retire: &BTreeSet<u32>) -> Vec<Vec<usize>> {
    let mut changed: BTreeSet<_> = faces
        .iter()
        .enumerate()
        .filter(|(_, t)| t.iter().any(|v| retire.contains(v)))
        .map(|(i, _)| i)
        .collect();
    let mut out = Vec::new();
    while let Some(seed) = changed.pop_first() {
        let mut stack = vec![seed];
        let mut group = vec![seed];
        while let Some(i) = stack.pop() {
            let near: Vec<_> = changed
                .iter()
                .copied()
                .filter(|&j| faces[i].iter().filter(|v| faces[j].contains(v)).count() >= 2)
                .collect();
            for j in near {
                changed.remove(&j);
                group.push(j);
                stack.push(j);
            }
        }
        group.sort_unstable();
        out.push(group);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_closed_vertex_fans_are_not_one_manifold_patch() {
        let faces = [
            [0, 2, 1],
            [0, 1, 3],
            [1, 2, 3],
            [2, 0, 3],
            [0, 5, 4],
            [0, 4, 6],
            [4, 5, 6],
            [5, 0, 6],
        ];
        assert!(boundary(&faces).unwrap().is_empty());
        assert!(!manifold_fans(&faces, &[]));
        assert_eq!(components(&faces), 2);
    }

    #[test]
    fn multiple_rim_cycles_are_not_a_disk() {
        let faces = [[0, 1, 2], [3, 4, 5]];
        let rim = boundary(&faces).unwrap();
        assert_eq!(rings(&rim).unwrap().len(), 2);
        assert_eq!(components(&faces), 2);
    }
}
