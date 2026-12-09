//! Geometry of the ×2 at the octant level (an octant is half an output block,
//! a quarter of a source block).
//!
//! * The output lattice has `2n − 1` blocks per axis: block `2x` sits on
//!   source block `x` ("node"), block `2x + 1` on the boundary between `x`
//!   and `x + 1` ("connector"). Output octant `q` lies inside source octant
//!   `(q + 1) / 2` (counted in source half-blocks), so the source cut into
//!   octants, read at the output scale, is the exact ×2 of the build (`E`).
//! * `T`, the core to keep, is `E` eroded by one octant in every direction
//!   (26-neighbourhood): a source wall of thickness `t` keeps `2t − 1`
//!   blocks, so a one-block wall stays one block thick and nothing grows in
//!   inner corners.
//! * Thinning removes the octants of `E \ T` one by one, only when they are
//!   *simple points* (removing them changes neither the pieces of matter,
//!   26-connected, nor the pieces of air, 6-connected, nor makes a tunnel).
//!   No hole can appear, whatever the blocks: where two pieces only touched
//!   through the doubled octants (diagonal seams, steps, fences next to a
//!   wall...), the octants that join them stay.

/// One byte of octant bits per output block.
#[derive(Clone)]
pub struct Octs {
    pub dims: [usize; 3],
    pub bits: Vec<u8>,
}

impl Octs {
    pub fn new(dims: [usize; 3]) -> Self {
        Self { dims, bits: vec![0; dims[0] * dims[1] * dims[2]] }
    }

    #[inline]
    pub fn index(&self, c: [usize; 3]) -> usize {
        (c[1] * self.dims[2] + c[2]) * self.dims[0] + c[0]
    }

    /// Cell and bit of an octant, or None outside the grid.
    #[inline]
    fn locate(&self, q: [i32; 3]) -> Option<(usize, u8)> {
        let mut c = [0usize; 3];
        for a in 0..3 {
            if q[a] < 0 {
                return None;
            }
            c[a] = (q[a] >> 1) as usize;
            if c[a] >= self.dims[a] {
                return None;
            }
        }
        let bit = (q[0] & 1) | (q[1] & 1) << 1 | (q[2] & 1) << 2;
        Some((self.index(c), bit as u8))
    }

    /// Octant value; outside the grid gives `outside`.
    #[inline]
    pub fn get_or(&self, q: [i32; 3], outside: bool) -> bool {
        match self.locate(q) {
            Some((i, b)) => self.bits[i] >> b & 1 == 1,
            None => outside,
        }
    }

    #[inline]
    pub fn get(&self, q: [i32; 3]) -> bool {
        self.get_or(q, false)
    }

    #[inline]
    pub fn clear(&mut self, q: [i32; 3]) {
        if let Some((i, b)) = self.locate(q) {
            self.bits[i] &= !(1 << b);
        }
    }

    /// Octants of every set bit, in cell order.
    pub fn for_each(&self, mut f: impl FnMut([i32; 3])) {
        let [dx, dy, dz] = self.dims;
        for y in 0..dy {
            for z in 0..dz {
                for x in 0..dx {
                    let v = self.bits[(y * dz + z) * dx + x];
                    if v == 0 {
                        continue;
                    }
                    for bit in 0..8 {
                        if v >> bit & 1 == 1 {
                            f([2 * x as i32 + (bit & 1), 2 * y as i32 + (bit >> 1 & 1), 2 * z as i32 + (bit >> 2 & 1)]);
                        }
                    }
                }
            }
        }
    }

    pub fn set(&mut self, q: [i32; 3]) {
        if let Some((i, b)) = self.locate(q) {
            self.bits[i] |= 1 << b;
        }
    }
}

/// Octants of `e` whose 26 neighbours are all in `e` (the edge of the grid
/// counts as matter, so walls on the border of the build keep their core).
pub fn erode(e: &Octs) -> Octs {
    let mut t = Octs::new(e.dims);
    e.for_each(|q| {
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if !e.get_or([q[0] + dx, q[1] + dy, q[2] + dz], true) {
                        return;
                    }
                }
            }
        }
        t.set(q);
    });
    t
}

/// Position `i` in a 3×3×3 neighbourhood: `(dx+1) + 3(dy+1) + 9(dz+1)`.
const CENTRE: usize = 13;

struct Tables {
    adj26: [u32; 27],
    adj6: [u32; 27],
    n6: u32,
    n18: u32,
}

const fn tables() -> Tables {
    let mut adj26 = [0u32; 27];
    let mut adj6 = [0u32; 27];
    let mut n6 = 0u32;
    let mut n18 = 0u32;
    let mut i = 0;
    while i < 27 {
        let (ix, iy, iz) = ((i % 3) as i32, (i / 3 % 3) as i32, (i / 9) as i32);
        let dist = (ix - 1).abs() + (iy - 1).abs() + (iz - 1).abs();
        if dist == 1 {
            n6 |= 1 << i;
        }
        if dist >= 1 && dist <= 2 {
            n18 |= 1 << i;
        }
        let mut j = 0;
        while j < 27 {
            let (jx, jy, jz) = ((j % 3) as i32, (j / 3 % 3) as i32, (j / 9) as i32);
            let (ax, ay, az) = ((ix - jx).abs(), (iy - jy).abs(), (iz - jz).abs());
            if i != j && j != CENTRE && i != CENTRE {
                if ax <= 1 && ay <= 1 && az <= 1 {
                    adj26[i] |= 1 << j;
                }
                if ax + ay + az == 1 {
                    adj6[i] |= 1 << j;
                }
            }
            j += 1;
        }
        i += 1;
    }
    Tables { adj26, adj6, n6, n18 }
}

const TABLES: Tables = tables();

/// Grow `seed` inside `set` along `adj`.
#[inline]
fn flood(seed: u32, set: u32, adj: &[u32; 27]) -> u32 {
    let mut comp = seed;
    let mut frontier = seed;
    while frontier != 0 {
        let i = frontier.trailing_zeros() as usize;
        frontier &= frontier - 1;
        let nb = adj[i] & set & !comp;
        comp |= nb;
        frontier |= nb;
    }
    comp
}

/// True if removing the (matter) octant at the centre of `nb` keeps the
/// topology: one 26-connected piece of matter around it, and one
/// 6-connected piece of air touching it (Bertrand & Malandain).
#[inline]
pub fn is_simple(nb: u32) -> bool {
    let t = &TABLES;
    let solid = nb & !(1 << CENTRE);
    if solid == 0 {
        return false;
    }
    let first = 1u32 << solid.trailing_zeros();
    if flood(first, solid, &t.adj26) != solid {
        return false;
    }
    let air = !nb & t.n18 & ((1 << 27) - 1);
    let touching = air & t.n6;
    if touching == 0 {
        return false;
    }
    let comp = flood(1 << touching.trailing_zeros(), air, &t.adj6);
    touching & !comp == 0
}

/// 3×3×3 neighbourhood bits of an octant (outside the grid is air).
#[inline]
pub fn neighbourhood(r: &Octs, q: [i32; 3]) -> u32 {
    let mut nb = 0u32;
    let mut i = 0;
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                if r.get([q[0] + dx, q[1] + dy, q[2] + dz]) {
                    nb |= 1 << i;
                }
                i += 1;
            }
        }
    }
    nb
}

/// Removal order: connector octants before node octants (a sheet that can
/// sit on either keeps the node side), then the side nearer the centre
/// (walls keep their outer face, as the far half of a doubled run), then
/// lower before upper (floors keep their top), then an angle that turns with
/// the build so a quarter-turn symmetric build stays symmetric.
fn removal_key(q: [i32; 3], qdims: [i32; 3]) -> u64 {
    let node = ((q[0] >> 1) & 1 == 0) as u64 + ((q[1] >> 1) & 1 == 0) as u64 + ((q[2] >> 1) & 1 == 0) as u64;
    let dx = i64::from(2 * q[0] - (qdims[0] - 1));
    let dz = i64::from(2 * q[2] - (qdims[2] - 1));
    let r2 = (dx * dx + dz * dz) as u64;
    let quarter = std::f64::consts::FRAC_PI_2;
    let ang = if dx == 0 && dz == 0 { 0.0 } else { (dz as f64).atan2(dx as f64).rem_euclid(quarter) / quarter };
    let ang = ((ang * 255.0) as u64).min(255);
    (node << 61) | (r2.min((1 << 33) - 1) << 28) | ((q[1] as u64).min((1 << 20) - 1) << 8) | ang
}

/// Thin `e` towards `t`; returns the octants kept and how many were removed.
pub fn thin(e: &Octs, t: &Octs) -> (Octs, usize) {
    let mut r = e.clone();
    let qd = [2 * e.dims[0] as i32, 2 * e.dims[1] as i32, 2 * e.dims[2] as i32];
    let mut cand: Vec<(u64, [i32; 3])> = Vec::new();
    e.for_each(|q| {
        if !t.get(q) {
            cand.push((removal_key(q, qd), q));
        }
    });
    cand.sort_unstable_by_key(|c| c.0);
    let mut removed = 0;
    loop {
        let mut changed = 0;
        cand.retain(|&(_, q)| {
            if !r.get(q) {
                return false;
            }
            if is_simple(neighbourhood(&r, q)) {
                r.clear(q);
                changed += 1;
                false
            } else {
                true
            }
        });
        removed += changed;
        if changed == 0 {
            break;
        }
    }
    (r, removed)
}
