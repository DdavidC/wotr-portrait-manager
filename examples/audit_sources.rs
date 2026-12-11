//! Read-only audit of a real source. All cache writes stay in target/audit-cache.
use anyhow::{Context, Result};
use std::{path::PathBuf, sync::atomic::AtomicBool, time::Instant};
use wotr_portrait_manager::{model::SourceRoot, scan};

fn main() -> Result<()> {
    let source = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .context("Pass the source directory")?,
    );
    let cache = std::env::current_dir()?.join("target/audit-cache");
    let started = Instant::now();
    let result = scan::scan(
        &[SourceRoot {
            id: "audit".into(),
            path: source,
        }],
        &[],
        &cache,
        &AtomicBool::new(false),
        |_| {},
    )?;
    println!(
        "assets={} sets={} originals={} needs_review={} warnings={} seconds={:.2}",
        result.assets.len(),
        result.assets.iter().filter(|a| !a.is_original()).count(),
        result.assets.iter().filter(|a| a.is_original()).count(),
        result
            .assets
            .iter()
            .filter(|a| !a.issues().is_empty())
            .count(),
        result.warnings.len(),
        started.elapsed().as_secs_f32()
    );
    for asset in result.assets.iter().filter(|a| {
        a.slots
            .iter()
            .flatten()
            .any(|i| !i.png || i.error.is_some())
    }) {
        println!("{}: {:?}", asset.label, asset.issues());
    }
    Ok(())
}
