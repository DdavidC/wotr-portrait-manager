//! Real OS smoke test, using only unique disposable directories on C: and E:.
//! Sends one tiny synthetic portrait folder to the Windows Recycle Bin.
use anyhow::{Result, ensure};
use std::{fs, sync::atomic::AtomicBool};
use wotr_portrait_manager::{model::*, scan, source_ops::*};

fn main() -> Result<()> {
    let first = tempfile::tempdir()?;
    let staging = std::env::current_dir()?.join("target/source-smoke");
    fs::create_dir_all(&staging)?;
    let second = tempfile::tempdir_in(&staging)?;
    let a = first.path().join("source");
    let b = second.path().join("destination");
    let app = second.path().join("app");
    fs::create_dir_all(a.join("pack/empty"))?;
    fs::create_dir_all(&b)?;
    fs::create_dir_all(&app)?;
    image::RgbImage::new(10, 12).save(a.join("pack/Medium.png"))?;
    fs::write(a.join("pack/readme.txt"), "isolated native smoke test")?;
    let roots = vec![
        SourceRoot {
            id: "first".into(),
            path: a.clone(),
        },
        SourceRoot {
            id: "second".into(),
            path: b.clone(),
        },
    ];
    let assets = scan::scan(
        &roots,
        &[],
        &app.join("thumbnails"),
        &AtomicBool::new(false),
        |_| {},
    )?
    .assets;
    let mut state = AppState {
        sources: roots.clone(),
        assets,
        ..Default::default()
    };
    let scope = Scope::new(&app, &roots);
    let cancel = AtomicBool::new(false);
    println!(
        "Isolated cross-volume roots: {} -> {}",
        a.display(),
        b.display()
    );
    let p = plan(
        &scope,
        &[Request {
            asset: state.assets[0].clone(),
            name: NameChoice::Skip,
        }],
        Some(&b),
    )?;
    let record = execute(&p, &mut state, &cancel, |s| println!("{s}"))?;
    ensure!(!record.pending(), "{}", record.message);
    ensure!(b.join("pack/empty").is_dir());
    let record = undo_latest(&app, &mut state, &cancel, |s| println!("{s}"))?;
    ensure!(!record.pending(), "{}", record.message);
    ensure!(a.join("pack/empty").is_dir());
    let p = plan(
        &scope,
        &[Request {
            asset: state.assets[0].clone(),
            name: NameChoice::Skip,
        }],
        None,
    )?;
    let record = execute(&p, &mut state, &cancel, |s| println!("{s}"))?;
    ensure!(!record.pending(), "{}", record.message);
    ensure!(!a.join("pack").exists());
    ensure!(state.assets.is_empty());
    println!("PASS: real cross-volume move, undo, recycle-only deletion and state synchronization");
    Ok(())
}
