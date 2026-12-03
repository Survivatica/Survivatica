// No console window behind the app on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

//! Survivatica: view and prepare Litematica schematics for survival builds.

mod app;
mod branding;
mod dialogs;
mod document;
mod file_assoc;
mod icons;
mod jobs;
mod library;
mod locator;
mod notifications;
mod pages;
mod projects;
mod resources;
mod settings;
mod theme;
mod thumbnails;
mod timefmt;
mod tracker;
#[cfg(test)]
mod ui_snapshots;
mod update;
mod viewport;

use std::sync::Arc;

use eframe::egui;
use eframe::egui_wgpu::{self, WgpuSetup, WgpuSetupCreateNew, wgpu};

fn main() -> eframe::Result {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("warn,survivatica=info,litestudio=info"),
    )
    .init();
    // `survivatica --associate`: open .litematic files with this executable
    // (used by the Linux install script), then quit.
    if std::env::args().nth(1).as_deref() == Some("--associate") {
        let result = file_assoc::current_exe().ok_or_else(|| "can't find the executable".to_owned()).and_then(|exe| {
            file_assoc::register(&exe)?;
            Ok(exe)
        });
        match result {
            Ok(exe) => println!(".litematic files now open with {}", exe.display()),
            Err(e) => {
                eprintln!("couldn't associate .litematic files: {e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    branding::migrate_storage();
    update::clean_previous();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(branding::NAME)
            .with_app_id(branding::APP_ID)
            .with_icon(branding::window_icon())
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([980.0, 620.0])
            .with_drag_and_drop(true),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: wgpu_options(),
        ..Default::default()
    };
    eframe::run_native(branding::NAME, options, Box::new(|cc| Ok(Box::new(app::LitestudioApp::new(cc)?))))
}

/// Request the limits the renderer benefits from (texture array layers).
fn wgpu_options() -> egui_wgpu::WgpuConfiguration {
    let setup = WgpuSetupCreateNew {
        device_descriptor: Arc::new(|adapter: &wgpu::Adapter| wgpu::DeviceDescriptor {
            label: Some("litestudio device"),
            required_limits: litestudio_render::preferred_limits(&adapter.limits()),
            ..Default::default()
        }),
        ..WgpuSetupCreateNew::without_display_handle()
    };
    egui_wgpu::WgpuConfiguration { wgpu_setup: WgpuSetup::CreateNew(setup), ..Default::default() }
}
