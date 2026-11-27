use glam::IVec3;

/// Axis-aligned box of block positions: `min` inclusive, `max` exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockBox {
    pub min: IVec3,
    pub max: IVec3,
}

impl BlockBox {
    pub fn new(min: IVec3, max: IVec3) -> Self {
        debug_assert!(min.cmple(max).all(), "inverted box {min} {max}");
        Self { min, max }
    }

    pub fn from_min_size(min: IVec3, size: IVec3) -> Self {
        Self::new(min, min + size)
    }

    pub fn size(&self) -> IVec3 {
        self.max - self.min
    }

    pub fn volume(&self) -> u64 {
        let s = self.size().max(IVec3::ZERO).as_u64vec3();
        s.x * s.y * s.z
    }

    pub fn is_empty(&self) -> bool {
        self.size().cmple(IVec3::ZERO).any()
    }

    pub fn contains(&self, p: IVec3) -> bool {
        p.cmpge(self.min).all() && p.cmplt(self.max).all()
    }

    pub fn intersection(&self, o: &Self) -> Option<Self> {
        let b = Self { min: self.min.max(o.min), max: self.max.min(o.max) };
        (!b.is_empty()).then_some(b)
    }

    pub fn intersects(&self, o: &Self) -> bool {
        self.intersection(o).is_some()
    }

    pub fn union(&self, o: &Self) -> Self {
        Self { min: self.min.min(o.min), max: self.max.max(o.max) }
    }

    /// Split along `axis` (0=x,1=y,2=z) at coordinate `at`: `[min, at)` and `[at, max)`.
    pub fn split(&self, axis: usize, at: i32) -> (Self, Self) {
        let mut a = *self;
        let mut b = *self;
        a.max[axis] = at;
        b.min[axis] = at;
        (a, b)
    }

    /// Smallest box containing all points (None if empty).
    pub fn enclosing(points: impl IntoIterator<Item = IVec3>) -> Option<Self> {
        let mut it = points.into_iter();
        let first = it.next()?;
        let (mn, mx) = it.fold((first, first), |(mn, mx), p| (mn.min(p), mx.max(p)));
        Some(Self::new(mn, mx + IVec3::ONE))
    }
}
