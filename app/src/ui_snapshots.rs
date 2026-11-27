//! Renders the real app offscreen (wgpu) to PNG files, for reviewing the UI
//! without a window:
//!
//! cargo test -p litestudio --release -- --ignored ui_snapshots --nocapture
//!
//! Uses the Minecraft client in Litestudio's cache when present (real
//! textures), flat colours otherwise. Images go to `target/ui-snapshots/`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui;
use egui_kittest::Harness;
use glam::IVec3;
use litestudio_schematic::{Litematic, Structure};

use crate::app::LitestudioApp;
use crate::pages::Page;

fn workspace() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn save(harness: &mut Harness<'_, LitestudioApp>, name: &str) {
    let dir = workspace().join("target/ui-snapshots");
    std::fs::create_dir_all(&dir).unwrap();
    let image = harness.render().expect("render");
    let path = dir.join(format!("{name}.png"));
    image.save(&path).unwrap();
    println!("wrote {}", path.display());
}

/// Step until `done` holds (background jobs run on other threads).
fn settle(harness: &mut Harness<'_, LitestudioApp>, done: impl Fn(&LitestudioApp) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(90);
    while !done(harness.state()) && Instant::now() < deadline {
        harness.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    harness.run_steps(4);
}

/// A fake survival capture of `base`: 60 % of the blocks, shifted, with a dirt floor.
fn synthetic_capture(base: &std::path::Path, out: &std::path::Path) {
    let mut s = Structure::from_litematic(&Litematic::read(base).unwrap()).unwrap();
    let offset = IVec3::new(13, -2, 7);
    let keep: Vec<bool> = s.positions.iter().map(|p| (p.x * 31 + p.y * 17 + p.z * 13).rem_euclid(10) < 6).collect();
    let mut k = 0;
    s.states.retain(|_| (keep[k], k += 1).0);
    k = 0;
    s.positions.retain(|_| (keep[k], k += 1).0);
    for p in &mut s.positions {
        *p += offset;
    }
    for b in &mut s.source_boxes {
        b.min += offset;
        b.max += offset;
    }
    s.tile_entities.clear();
    s.entities.clear();
    let regions = s.source_output_regions(&[]);
    s.to_litematic(&regions, s.metadata.clone()).unwrap().write(out).unwrap();
}

#[test]
#[ignore = "writes images for manual review"]
fn ui_snapshots() {
    let sample = workspace().join("shématics/Temple Piramyde Final.litematic");
    let jar = litestudio_assets::install::cache_dir().join("versions/1.21.11.jar");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1500.0, 920.0))
        .wgpu()
        .build_eframe(|cc| LitestudioApp::new(cc).unwrap());
    let ctx = harness.ctx.clone();
    if jar.exists() {
        harness.state_mut().use_resources_for_test(&ctx, vec![jar]);
    }
    settle(&mut harness, |app| app.is_idle_for_test());
    save(&mut harness, "01-home");

    harness.state_mut().open_for_test(&ctx, sample.clone());
    settle(&mut harness, |app| app.is_idle_for_test());
    save(&mut harness, "02-inspect");

    harness.state_mut().navigate_for_test(Page::Replace);
    harness.run_steps(6);
    save(&mut harness, "03-replace");

    harness.state_mut().navigate_for_test(Page::Split);
    harness.state_mut().split_tool_for_test().set_capacity(120);
    harness.run_steps(2);
    harness.state_mut().start_split_for_test(&ctx);
    settle(&mut harness, |app| app.is_idle_for_test());
    save(&mut harness, "04-split");

    harness.state_mut().split_tool_for_test().select_for_test(&[0, 1, 2], true);
    harness.run_steps(2);
    settle(&mut harness, |app| app.is_idle_for_test());
    save(&mut harness, "05-split-selection");
    harness.state_mut().split_tool_for_test().select_for_test(&[], false);

    let capture = std::env::temp_dir().join("litestudio-capture-test.litematic");
    synthetic_capture(&sample, &capture);
    harness.state_mut().navigate_for_test(Page::Progress);
    harness.state_mut().progress_tool_for_test().load_capture_for_test(&ctx, capture);
    settle(&mut harness, |app| app.is_idle_for_test() && !app.progress_busy_for_test());
    save(&mut harness, "06-progress");

    harness.state_mut().navigate_for_test(Page::Home);
    harness.run_steps(3);
    save(&mut harness, "07-home-recent");
}
