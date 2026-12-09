//! The output grid: one palette index per output block.

use std::collections::HashMap;

use litestudio_materials::BlockCatalog;
use litestudio_schematic::{BlockState, IVec3};

use crate::blocks::{Info, classify};

pub struct Out {
    pub dims: [usize; 3],
    pub cells: Vec<u32>,
    pub palette: Vec<BlockState>,
    pub info: Vec<Info>,
    index: HashMap<BlockState, u32>,
}

impl Out {
    pub fn new(dims: [usize; 3], catalog: &BlockCatalog) -> Self {
        let air = BlockState::air();
        let info = vec![classify(&air, catalog)];
        Self {
            dims,
            cells: vec![0; dims[0] * dims[1] * dims[2]],
            palette: vec![air.clone()],
            info,
            index: HashMap::from([(air, 0)]),
        }
    }

    pub fn intern(&mut self, s: &BlockState, catalog: &BlockCatalog) -> u32 {
        if s.is_air() {
            return 0;
        }
        if let Some(&i) = self.index.get(s) {
            return i;
        }
        let i = self.palette.len() as u32;
        self.palette.push(s.clone());
        self.info.push(classify(s, catalog));
        self.index.insert(s.clone(), i);
        i
    }

    #[inline]
    pub fn inside(&self, p: IVec3) -> bool {
        p.x >= 0
            && p.y >= 0
            && p.z >= 0
            && (p.x as usize) < self.dims[0]
            && (p.y as usize) < self.dims[1]
            && (p.z as usize) < self.dims[2]
    }

    #[inline]
    pub fn idx(&self, p: IVec3) -> usize {
        (p.y as usize * self.dims[2] + p.z as usize) * self.dims[0] + p.x as usize
    }

    #[inline]
    pub fn get(&self, p: IVec3) -> u32 {
        if self.inside(p) { self.cells[self.idx(p)] } else { 0 }
    }

    pub fn state(&self, p: IVec3) -> &BlockState {
        &self.palette[self.get(p) as usize]
    }

    pub fn info_at(&self, p: IVec3) -> &Info {
        &self.info[self.get(p) as usize]
    }

    pub fn set(&mut self, p: IVec3, s: &BlockState, catalog: &BlockCatalog) {
        if self.inside(p) {
            let v = self.intern(s, catalog);
            let i = self.idx(p);
            self.cells[i] = v;
        }
    }

    pub fn pos(&self, i: usize) -> IVec3 {
        let dx = self.dims[0];
        let dz = self.dims[2];
        IVec3::new((i % dx) as i32, (i / (dx * dz)) as i32, (i / dx % dz) as i32)
    }

    pub fn non_air(&self) -> usize {
        self.cells.iter().filter(|&&c| c != 0).count()
    }
}
