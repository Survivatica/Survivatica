//! Build order of the regions.

use std::cmp::Ordering;

use litestudio_schematic::BlockBox;

/// Order in which to build `boxes`: a box never comes before a box below it
/// whose footprint overlaps (topological order on "is below"); among the
/// buildable ones, the closest to the previous box comes next (vertical
/// distance counts double). Returns indices into `boxes`.
pub fn build_order(boxes: &[BlockBox]) -> Vec<usize> {
    let n = boxes.len();
    if n <= 1 {
        return (0..n).collect();
    }
    let overlaps = |a: &BlockBox, b: &BlockBox, k: usize| a.min[k] < b.max[k] && b.min[k] < a.max[k];
    // below[i * n + j]: i must be built before j.
    let mut below = vec![false; n * n];
    let mut indeg = vec![0usize; n];
    for (i, a) in boxes.iter().enumerate() {
        for (j, b) in boxes.iter().enumerate() {
            if overlaps(a, b, 0) && overlaps(a, b, 2) && a.max.y <= b.min.y {
                below[i * n + j] = true;
                indeg[j] += 1;
            }
        }
    }
    let center: Vec<[f64; 3]> = boxes.iter().map(|b| ((b.min + b.max).as_dvec3() / 2.0).to_array()).collect();
    let cmp_f = |a: f64, b: f64| a.partial_cmp(&b).unwrap_or(Ordering::Equal);
    let mut done = vec![false; n];
    let mut order = Vec::with_capacity(n);
    let mut cur: Option<usize> = None;
    for _ in 0..n {
        let ready = (0..n).filter(|&k| indeg[k] == 0 && !done[k]);
        let key = |k: usize| {
            let dist = cur.map_or(0.0, |c| {
                let d = [center[k][0] - center[c][0], center[k][1] - center[c][1], center[k][2] - center[c][2]];
                d[0].hypot(d[2]) + 2.0 * d[1].abs()
            });
            (dist, boxes[k].min.y, center[k][0], center[k][2], k)
        };
        let k = ready
            .min_by(|&a, &b| {
                let (ka, kb) = (key(a), key(b));
                cmp_f(ka.0, kb.0)
                    .then(ka.1.cmp(&kb.1))
                    .then(cmp_f(ka.2, kb.2))
                    .then(cmp_f(ka.3, kb.3))
                    .then(ka.4.cmp(&kb.4))
            })
            .expect("'is below' is acyclic, so some region is always buildable");
        order.push(k);
        done[k] = true;
        for j in 0..n {
            if below[k * n + j] {
                indeg[j] -= 1;
            }
        }
        cur = Some(k);
    }
    order
}
