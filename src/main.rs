#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod ui;

use anyhow::{Context, Result};
use fs2::FileExt;
use std::fs::{self, OpenOptions};
use wotr_portrait_manager::storage;

fn run() -> Result<()> {
    let dir = if let Some(value) = std::env::var_os("WOTR_PM_DATA_DIR") {
        std::path::PathBuf::from(value)
    } else {
        storage::app_dir()?
    };
    storage::ensure_safe_path(&dir)?;
    fs::create_dir_all(&dir)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("app.lock"))?;
    lock.try_lock_exclusive()
        .context("工具已在執行；請切換至既有視窗")?;
    let state = storage::load_state(&dir)?;
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("WotR 肖像工坊")
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([1040.0, 700.0]),
        ..Default::default()
    };
    eframe::run_native(
        "WotR 肖像工坊",
        options,
        Box::new(move |cc| Ok(Box::new(ui::PortraitApp::new(cc, dir, state, lock)))),
    )
    .map_err(|e| anyhow::anyhow!("啟動視窗失敗：{e}"))
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e:#}");
        rfd::MessageDialog::new()
            .set_title("WotR 肖像工坊")
            .set_description(format!("{e:#}"))
            .set_level(rfd::MessageLevel::Error)
            .show();
    }
}
