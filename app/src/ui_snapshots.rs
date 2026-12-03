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
    harness.state_mut().clear_toasts_for_test();
    harness.run_steps(1);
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
    let sample = workspace().join("samples/Pyramid Temple.litematic");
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
    harness.run_steps(2);
    settle(&mut harness, |app| !app.replace_page_busy_for_test());
    save(&mut harness, "03-replace");
    harness.state_mut().replace_page_for_test().preset_for_test(litestudio_substitute::Preset::Balanced);
    harness.run_steps(4);
    save(&mut harness, "03b-replace-balanced");
    harness.state_mut().replace_page_for_test().configure_for_test(|c| {
        let wood = c.families.entry(litestudio_substitute::FamilyId::Wood).or_default();
        wood.enabled = true;
        wood.keep = ["spruce".to_owned()].into();
        c.overrides
            .insert("minecraft:campfire".into(), litestudio_substitute::Override::Replace("minecraft:lantern".into()));
    });
    harness.state_mut().replace_page_for_test().show_result_for_test(false, true);
    harness.run_steps(4);
    save(&mut harness, "03c-replace-by-target");
    harness.state_mut().replace_page_for_test().show_result_for_test(true, false);
    harness.run_steps(4);
    save(&mut harness, "03d-replace-final-list");
    harness.state_mut().replace_page_for_test().show_result_for_test(false, false);
    harness.state_mut().replace_page_for_test().open_picker_for_test(vec!["minecraft:andesite_slab".into()]);
    harness.run_steps(6);
    save(&mut harness, "03e-replace-picker");
    harness.state_mut().replace_page_for_test().close_picker_for_test();
    harness.state_mut().replace_page_for_test().open_picker_for_test(vec![]);
    harness.run_steps(6);
    save(&mut harness, "03f-replace-picker-new");
    harness.state_mut().replace_page_for_test().close_picker_for_test();

    let request = crate::locator::LocateRequest {
        label: "mossy_cobblestone becomes cobblestone".into(),
        ids: vec!["minecraft:mossy_cobblestone".into()],
        mapping: Some(std::sync::Arc::new(
            [("minecraft:mossy_cobblestone".to_owned(), "minecraft:cobblestone".to_owned())].into(),
        )),
    };
    harness.state_mut().locate_for_test(&ctx, request, true);
    settle(&mut harness, |app| app.is_idle_for_test());
    std::thread::sleep(Duration::from_millis(1100));
    harness.run_steps(4);
    save(&mut harness, "03g-locate");
    harness.state_mut().close_locator_for_test();

    harness.state_mut().navigate_for_test(Page::Prune);
    harness.run_steps(2);
    settle(&mut harness, |app| app.is_idle_for_test() && !app.prune_busy_for_test());
    save(&mut harness, "03h-prune");
    harness.state_mut().prune_tool_for_test().show_for_test(Some(true));
    harness.run_steps(2);
    settle(&mut harness, |app| app.is_idle_for_test());
    save(&mut harness, "03i-prune-removed");
    harness.state_mut().prune_tool_for_test().show_for_test(Some(false));
    harness.run_steps(2);
    settle(&mut harness, |app| app.is_idle_for_test());
    save(&mut harness, "03j-prune-result");
    harness.state_mut().prune_tool_for_test().show_for_test(None);
    harness.run_steps(2);
    settle(&mut harness, |app| app.is_idle_for_test());
    harness.state_mut().prune_tool_for_test().height_tab_for_test(8);
    harness.state_mut().prune_tool_for_test().show_for_test(Some(false));
    harness.run_steps(2);
    settle(&mut harness, |app| app.is_idle_for_test() && !app.prune_busy_for_test());
    harness.run_steps(2);
    settle(&mut harness, |app| app.is_idle_for_test());
    save(&mut harness, "03k-prune-height");
    harness.state_mut().prune_tool_for_test().types_tab_for_test(&["minecraft:andesite", "minecraft:dirt"]);
    harness.state_mut().prune_tool_for_test().show_for_test(Some(true));
    harness.run_steps(2);
    settle(&mut harness, |app| app.is_idle_for_test() && !app.prune_busy_for_test());
    harness.run_steps(2);
    settle(&mut harness, |app| app.is_idle_for_test());
    save(&mut harness, "03l-prune-types");
    harness.state_mut().prune_tool_for_test().show_for_test(None);
    harness.run_steps(2);
    settle(&mut harness, |app| app.is_idle_for_test());

    harness.state_mut().navigate_for_test(Page::Split);
    harness.state_mut().split_tool_for_test().set_capacity_for_test(120);
    harness.run_steps(2);
    harness.state_mut().start_split_for_test(&ctx);
    settle(&mut harness, |app| app.is_idle_for_test());
    save(&mut harness, "04-split");

    harness.state_mut().split_tool_for_test().select_for_test(&[0, 1, 2]);
    harness.run_steps(2);
    settle(&mut harness, |app| app.is_idle_for_test());
    save(&mut harness, "05-split-selection");
    harness.state_mut().split_tool_for_test().select_for_test(&[]);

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

/// Progress read from a world save: the build placed rotated in a synthetic
/// world, 60 % built with a few wrong blocks, shown in each view mode.
#[test]
#[ignore = "writes images for manual review"]
fn ui_snapshot_world_progress() {
    use litestudio_compare::{Mirror, Rotation, Transform};
    use litestudio_schematic::BlockState;

    let sample = workspace().join("samples/Pyramid Temple.litematic");
    let jar = litestudio_assets::install::cache_dir().join("versions/1.21.11.jar");
    let base = Structure::from_litematic(&Litematic::read(&sample).unwrap()).unwrap();
    let placed = Transform::new(Rotation::R90, Mirror::None, IVec3::new(500, 64, -300));
    let bounds = placed.apply_box(&base.bounds().unwrap());
    let mut blocks = Vec::new();
    for x in bounds.min.x - 8..bounds.max.x + 8 {
        for z in bounds.min.z - 8..bounds.max.z + 8 {
            for y in 56..63 {
                blocks.push((IVec3::new(x, y, z), BlockState::simple("stone")));
            }
            blocks.push((IVec3::new(x, 63, z), BlockState::simple("grass_block")));
        }
    }
    for (&p, &s) in base.positions.iter().zip(&base.states) {
        let at = placed.apply_pos(p);
        match (p.x * 31 + p.y * 17 + p.z * 13).rem_euclid(10) {
            0..6 => blocks.push((at, placed.apply_state(&base.palette[s as usize]))),
            6 if p.y % 7 == 0 => blocks.push((at, BlockState::simple("cobblestone"))),
            _ => {}
        }
    }
    let world = std::env::temp_dir().join(format!("litestudio-snapshot-world-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&world);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as u32;
    litestudio_world::testutil::write_world(&world, &blocks, now - 40);

    let mut harness = Harness::builder()
        .with_size(egui::vec2(1500.0, 1700.0))
        .wgpu()
        .build_eframe(|cc| LitestudioApp::new(cc).unwrap());
    let ctx = harness.ctx.clone();
    if jar.exists() {
        harness.state_mut().use_resources_for_test(&ctx, vec![jar]);
    }
    settle(&mut harness, |app| app.is_idle_for_test());
    harness.state_mut().open_for_test(&ctx, sample);
    settle(&mut harness, |app| app.is_idle_for_test());
    harness.state_mut().navigate_for_test(Page::Progress);
    harness.run_steps(2);
    let center = (bounds.min + bounds.max) / 2 + IVec3::new(3, 0, -4);
    harness.state_mut().read_world_for_test(&ctx, world.clone(), IVec3::new(center.x, 64, center.z));
    settle(&mut harness, |app| app.is_idle_for_test() && !app.progress_busy_for_test());
    save(&mut harness, "10-progress-world");
    for (mode, name) in [
        (crate::pages::ViewMode::Everything, "11-progress-world-everything"),
        (crate::pages::ViewMode::Built, "12-progress-world-built"),
        (crate::pages::ViewMode::Remaining, "13-progress-world-remaining"),
    ] {
        harness.state_mut().progress_tool_for_test().show_for_test(mode);
        harness.run_steps(3);
        settle(&mut harness, |app| app.is_idle_for_test() && !app.progress_busy_for_test());
        save(&mut harness, name);
    }
    // More is built, the game saves: a refresh only reads the chunks saved since.
    for (&p, &s) in base.positions.iter().zip(&base.states) {
        if (p.x * 31 + p.y * 17 + p.z * 13).rem_euclid(10) == 7 && p.y < 12 {
            blocks.push((placed.apply_pos(p), placed.apply_state(&base.palette[s as usize])));
        }
    }
    litestudio_world::testutil::write_world(&world, &blocks, now);
    harness.state_mut().progress_tool_for_test().refresh_for_test(&ctx);
    harness.run_steps(3);
    settle(&mut harness, |app| app.is_idle_for_test() && !app.progress_busy_for_test());
    save(&mut harness, "14-progress-world-refreshed");
    std::fs::remove_dir_all(&world).unwrap();
}

/// The whole rules column of the replace page, in a tall window, then in a
/// small one with every material listed (chips must wrap, nothing overflows).
#[test]
#[ignore = "writes images for manual review"]
fn ui_snapshot_replace_rules() {
    replace_rules_at(egui::vec2(1500.0, 2600.0), "08-replace-rules-strong", false);
    replace_rules_at(egui::vec2(1150.0, 1900.0), "09-replace-rules-narrow", true);
}

fn replace_rules_at(size: egui::Vec2, name: &str, all_materials: bool) {
    let sample = workspace().join("samples/Pyramid Temple.litematic");
    let jar = litestudio_assets::install::cache_dir().join("versions/1.21.11.jar");
    let mut harness = Harness::builder().with_size(size).wgpu().build_eframe(|cc| LitestudioApp::new(cc).unwrap());
    let ctx = harness.ctx.clone();
    if jar.exists() {
        harness.state_mut().use_resources_for_test(&ctx, vec![jar]);
    }
    harness.state_mut().open_for_test(&ctx, sample);
    settle(&mut harness, |app| app.is_idle_for_test());
    harness.state_mut().navigate_for_test(Page::Replace);
    harness.run_steps(2);
    settle(&mut harness, |app| !app.replace_page_busy_for_test());
    harness.state_mut().replace_page_for_test().preset_for_test(litestudio_substitute::Preset::Strong);
    if all_materials {
        harness.state_mut().replace_page_for_test().show_all_materials_for_test();
        harness.state_mut().replace_page_for_test().configure_for_test(|c| {
            for f in litestudio_substitute::FamilyId::ALL {
                c.families.entry(f).or_default().enabled = true;
            }
        });
    }
    harness.run_steps(6);
    save(&mut harness, name);
}
