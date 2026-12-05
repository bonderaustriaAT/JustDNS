// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

#![windows_subsystem = "windows"]

use std::path::PathBuf;

use eframe::egui;
use justdns_bundle_viewer::app::ViewerApp;

fn main() -> eframe::Result {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Some(code) = justdns_bundle_viewer::cli::run(&args) {
        std::process::exit(code);
    }
    let path = args.first().map(PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("JustDNS Bundle Viewer")
            .with_inner_size([1200.0, 820.0])
            .with_min_inner_size([720.0, 460.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "JustDNS Bundle Viewer",
        options,
        Box::new(move |cc| Ok(Box::new(ViewerApp::new(cc, path)))),
    )
}
