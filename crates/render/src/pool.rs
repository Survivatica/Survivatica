//! Paged GPU storage for chunk meshes.
//!
//! Meshes are sub-allocated from a few large buffers ("pages") instead of one
//! buffer per chunk, so binds are per page rather than per chunk. Pages never
//! move, which keeps uploads simple (no growth copies) and keeps every buffer
//! under the device binding limits.

/// Bytes per page (also the max storage-buffer binding we rely on).
const PAGE_BYTES: u64 = 32 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allocation {
    pub page: u32,
    /// Offset and length in vertices.
    pub offset: u32,
    pub len: u32,
}

/// First-fit free list over `0..capacity` with coalescing.
#[derive(Debug, Clone)]
pub struct FreeList {
    capacity: u32,
    /// Free ranges (offset, len), sorted by offset, never adjacent.
    free: Vec<(u32, u32)>,
}

impl FreeList {
    pub fn new(capacity: u32) -> Self {
        Self { capacity, free: vec![(0, capacity)] }
    }

    pub fn alloc(&mut self, len: u32) -> Option<u32> {
        let i = self.free.iter().position(|&(_, l)| l >= len)?;
        let (off, l) = self.free[i];
        if l == len {
            self.free.remove(i);
        } else {
            self.free[i] = (off + len, l - len);
        }
        Some(off)
    }

    pub fn release(&mut self, offset: u32, len: u32) {
        let i = self.free.partition_point(|&(o, _)| o < offset);
        self.free.insert(i, (offset, len));
        if i + 1 < self.free.len() && self.free[i].0 + self.free[i].1 == self.free[i + 1].0 {
            self.free[i].1 += self.free[i + 1].1;
            self.free.remove(i + 1);
        }
        if i > 0 && self.free[i - 1].0 + self.free[i - 1].1 == self.free[i].0 {
            self.free[i - 1].1 += self.free[i].1;
            self.free.remove(i);
        }
    }

    pub fn used(&self) -> u32 {
        self.capacity - self.free.iter().map(|f| f.1).sum::<u32>()
    }
}

struct Page {
    buffer: wgpu::Buffer,
    capacity: u32,
    list: FreeList,
}

/// A pool of fixed-size elements (vertices or packed quads).
pub struct BufferPool {
    pages: Vec<Page>,
    label: &'static str,
    element_size: u64,
    usage: wgpu::BufferUsages,
}

impl BufferPool {
    pub fn new(label: &'static str, element_size: u64, usage: wgpu::BufferUsages) -> Self {
        Self { pages: Vec::new(), label, element_size, usage: usage | wgpu::BufferUsages::COPY_DST }
    }

    pub fn page_buffer(&self, page: u32) -> &wgpu::Buffer {
        &self.pages[page as usize].buffer
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// (bytes reserved on the GPU, bytes in use)
    pub fn memory(&self) -> (u64, u64) {
        let total = self.pages.iter().map(|p| u64::from(p.capacity)).sum::<u64>() * self.element_size;
        let used = self.pages.iter().map(|p| u64::from(p.list.used())).sum::<u64>() * self.element_size;
        (total, used)
    }

    /// Allocate room for `data` (raw element bytes) and upload it.
    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &[u8]) -> Allocation {
        let len = (data.len() as u64 / self.element_size) as u32;
        debug_assert!(len > 0 && (data.len() as u64).is_multiple_of(self.element_size));
        let found = self.pages.iter_mut().enumerate().find_map(|(i, p)| p.list.alloc(len).map(|o| (i, o)));
        let (page, offset) = found.unwrap_or_else(|| {
            let capacity = ((PAGE_BYTES / self.element_size) as u32).max(len);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size: u64::from(capacity) * self.element_size,
                usage: self.usage,
                mapped_at_creation: false,
            });
            let mut list = FreeList::new(capacity);
            let offset = list.alloc(len).expect("a fresh page fits the allocation");
            self.pages.push(Page { buffer, capacity, list });
            (self.pages.len() - 1, offset)
        });
        queue.write_buffer(&self.pages[page].buffer, u64::from(offset) * self.element_size, data);
        Allocation { page: page as u32, offset, len }
    }

    pub fn free(&mut self, a: Allocation) {
        self.pages[a.page as usize].list.release(a.offset, a.len);
    }

    pub fn clear(&mut self) {
        self.pages.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_fit_and_coalescing() {
        let mut f = FreeList::new(100);
        let (a, b, c) = (f.alloc(10).unwrap(), f.alloc(20).unwrap(), f.alloc(30).unwrap());
        assert_eq!((a, b, c), (0, 10, 30));
        assert_eq!(f.used(), 60);
        f.release(b, 20);
        assert_eq!(f.alloc(15), Some(10), "reuses the hole");
        f.release(10, 15);
        f.release(a, 10);
        f.release(c, 30);
        assert_eq!(f.free, vec![(0, 100)]);
        assert_eq!(f.alloc(101), None);
    }
}
