//! cargo run --release -p litestudio-mesh --example mesh_bench -- <file.litematic>
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use litestudio_mesh::{RenderPalette, VisibilityFilter, VoxelWorld, coords_center_out, mesh_chunks};
use litestudio_schematic::{Litematic, Structure};

fn main() {
    let path = std::env::args().nth(1).expect("usage: mesh_bench <file.litematic>");
    let t = Instant::now();
    let lit = Litematic::read(&path).expect("read");
    let t_read = t.elapsed();
    let t = Instant::now();
    let s = Structure::from_litematic(&lit).expect("structure");
    let t_struct = t.elapsed();
    let t = Instant::now();
    let world = VoxelWorld::from_structure(&s);
    let table = RenderPalette::flat(&s.palette);
    let t_world = t.elapsed();
    let t = Instant::now();
    let coords = coords_center_out(&world);
    let stats = Mutex::new((0usize, 0usize, 0usize));
    let split = Mutex::new((0usize, 0usize));
    mesh_chunks(&world, &table, &VisibilityFilter::default(), &coords, &AtomicBool::new(false), &|m| {
        let mut st = stats.lock().unwrap();
        st.0 += m.grid.len() + m.model.len() / 4;
        st.1 += m.grid_translucent.len() + m.model_translucent.len() / 4;
        st.2 += m.byte_size();
        let mut sp = split.lock().unwrap();
        sp.0 += m.grid.len() + m.grid_translucent.len();
        sp.1 += (m.model.len() + m.model_translucent.len()) / 4;
    });
    let t_mesh = t.elapsed();
    let (oq, tq, bytes) = stats.into_inner().unwrap();
    println!("{path}");
    println!("  blocks {:>12}  palette {}  chunks {}", s.block_count(), s.palette.len(), world.chunk_count());
    println!(
        "  quads  {:>12}  opaque {oq}  translucent {tq}  ({:.1} quads/block)",
        oq + tq,
        (oq + tq) as f64 / s.block_count().max(1) as f64
    );
    let (g, md) = split.into_inner().unwrap();
    println!("  grid quads {g}  model quads {md}");
    println!("  vertex memory {:.1} MiB", bytes as f64 / 1048576.0);
    println!("  read {t_read:.2?}  structure {t_struct:.2?}  world {t_world:.2?}  mesh {t_mesh:.2?}");
}
