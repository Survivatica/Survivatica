//! The Rust reader must see exactly what Litemapy (the Python reference) sees
//! in the sample schematics. The digests in fixtures/litemapy_digests.json
//! were produced once with Litemapy 0.11 (sorted `x,y,z,state` rows, SHA-256).

use std::path::PathBuf;

use litestudio_schematic::{Litematic, Structure};
use sha2::{Digest, Sha256};

fn samples_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../shématics")
}

#[test]
fn sample_files_match_litemapy() {
    let fixtures: serde_json::Value = serde_json::from_str(include_str!("fixtures/litemapy_digests.json")).unwrap();
    let dir = samples_dir();
    if !dir.exists() {
        eprintln!("samples directory missing, skipping");
        return;
    }
    for (file, expected) in fixtures.as_object().unwrap() {
        let s = Structure::from_litematic(&Litematic::read(dir.join(file)).unwrap()).unwrap();
        let mut rows: Vec<_> =
            s.positions.iter().zip(&s.states).map(|(p, &st)| (p.to_array(), &s.palette[st as usize])).collect();
        rows.sort_by_key(|r| r.0);
        let mut h = Sha256::new();
        for (p, b) in rows {
            h.update(format!("{},{},{},{}\n", p[0], p[1], p[2], b));
        }
        let digest: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(s.block_count() as u64, expected["blocks"].as_u64().unwrap(), "{file}");
        assert_eq!(digest, expected["sha256"].as_str().unwrap(), "{file}");
        assert_eq!(s.tile_entities.len() as u64, expected["tile_entities"].as_u64().unwrap(), "{file}");
        assert_eq!(s.entities.len() as u64, expected["entities"].as_u64().unwrap(), "{file}");
    }
}
