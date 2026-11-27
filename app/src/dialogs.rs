//! Native file dialogs, run off the UI thread so the window keeps rendering.

use std::path::PathBuf;

use eframe::egui;

use crate::jobs::Job;

const FILTER_NAME: &str = "Schematic Litematica";

pub fn open_schematic(ctx: &egui::Context) -> Job<Option<PathBuf>> {
    Job::spawn("Ouvrir", ctx, |_| Ok(rfd::FileDialog::new().add_filter(FILTER_NAME, &["litematic"]).pick_file()))
}

pub fn save_schematic(ctx: &egui::Context, suggested: String) -> Job<Option<PathBuf>> {
    Job::spawn("Enregistrer", ctx, move |_| {
        Ok(rfd::FileDialog::new().add_filter(FILTER_NAME, &["litematic"]).set_file_name(suggested).save_file())
    })
}

pub fn pick_folder(ctx: &egui::Context) -> Job<Option<PathBuf>> {
    Job::spawn("Choisir un dossier", ctx, |_| Ok(rfd::FileDialog::new().pick_folder()))
}

/// A Minecraft client jar or a resource pack (.zip).
pub fn open_resource(ctx: &egui::Context) -> Job<Option<PathBuf>> {
    Job::spawn("Choisir des ressources", ctx, |_| {
        Ok(rfd::FileDialog::new().add_filter("Minecraft (.jar) ou resource pack (.zip)", &["jar", "zip"]).pick_file())
    })
}
