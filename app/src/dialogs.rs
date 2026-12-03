//! Native file dialogs, run off the UI thread so the window keeps rendering.

use std::path::PathBuf;

use eframe::egui;

use crate::jobs::Job;

const FILTER_NAME: &str = "Litematica schematic";

pub fn open_schematic(ctx: &egui::Context) -> Job<Option<PathBuf>> {
    Job::spawn("Open", ctx, |_| Ok(rfd::FileDialog::new().add_filter(FILTER_NAME, &["litematic"]).pick_file()))
}

pub fn save_schematic(ctx: &egui::Context, suggested: String) -> Job<Option<PathBuf>> {
    Job::spawn("Save", ctx, move |_| {
        Ok(rfd::FileDialog::new().add_filter(FILTER_NAME, &["litematic"]).set_file_name(suggested).save_file())
    })
}

pub fn pick_folder(ctx: &egui::Context) -> Job<Option<PathBuf>> {
    Job::spawn("Choose a folder", ctx, |_| Ok(rfd::FileDialog::new().pick_folder()))
}

/// A Minecraft client jar or a resource pack (.zip).
pub fn open_resource(ctx: &egui::Context) -> Job<Option<PathBuf>> {
    Job::spawn("Choose resources", ctx, |_| {
        Ok(rfd::FileDialog::new().add_filter("Minecraft (.jar) or resource pack (.zip)", &["jar", "zip"]).pick_file())
    })
}
