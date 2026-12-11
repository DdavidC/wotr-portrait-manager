use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use tempfile::TempDir;
use wotr_portrait_manager::{model::*, scan, source_ops::*};

impl Lab {
    fn state(&self) -> AppState {
        AppState {
            sources: self.scope.roots.clone(),
            assets: self.assets(),
            ..Default::default()
        }
    }
}
struct CopyBackend;
impl FileBackend for CopyBackend {
    fn force_copy(&self) -> bool {
        true
    }
    fn recycle(&self, _: &Path) -> anyhow::Result<()> {
        anyhow::bail!("test recycle unavailable")
    }
}
struct RefuseRecycle;
impl FileBackend for RefuseRecycle {
    fn recycle(&self, _: &Path) -> anyhow::Result<()> {
        anyhow::bail!("cannot recycle")
    }
}

#[test]
fn move_preserves_mapping_nested_assets_and_survives_restart_undo() {
    let l = Lab::new();
    let p = l.request("pack");
    l.asset("pack/old");
    let mut state = l.state();
    let id = p.asset.id.clone();
    state.mappings.push(Mapping {
        asset_id: id,
        target: TargetSpec {
            kind: TargetKind::Npc,
            name: "custom".into(),
        },
    });
    let plan = plan(&l.scope, &[p], Some(&l.b)).unwrap();
    let before = plan.items[0].contents.clone();
    let r = execute(&plan, &mut state, &AtomicBool::new(false), |_| {}).unwrap();
    assert!(!r.pending(), "{}", r.message);
    assert_eq!(r.completed(), 1);
    assert!(!l.a.join("pack").exists());
    assert_no_source_change(&l.b.join("pack"), &before);
    assert_eq!(state.assets.len(), 2);
    assert!(state.assets.iter().all(|a| a.source_id == "b"));
    assert_eq!(state.mappings[0].target.name, "custom");
    assert!(
        state
            .assets
            .iter()
            .any(|a| a.id == state.mappings[0].asset_id)
    );
    let mut loaded = wotr_portrait_manager::storage::load_state(&l.app).unwrap();
    let u = undo_latest(&l.app, &mut loaded, &AtomicBool::new(false), |_| {}).unwrap();
    assert!(!u.pending(), "{}", u.message);
    assert_no_source_change(&l.a.join("pack"), &before);
    assert!(!l.b.join("pack").exists());
    assert!(loaded.assets.iter().all(|a| a.source_id == "a"));
    assert_eq!(loaded.mappings[0].target.name, "custom");
}
#[test]
fn forced_copy_and_cleanup_preserve_empty_directories_and_unrelated_files() {
    let l = Lab::new();
    let r = l.request("pack");
    fs::create_dir(l.a.join("pack/empty")).unwrap();
    fs::write(l.a.join("pack/extra.txt"), "extra").unwrap();
    let mut state = l.state();
    let p = plan(&l.scope, &[r], Some(&l.b)).unwrap();
    let r = execute_with(
        &p,
        &mut state,
        &AtomicBool::new(false),
        |_| {},
        &CopyBackend,
    )
    .unwrap();
    assert!(!r.pending(), "{}", r.message);
    assert_no_source_change(&l.b.join("pack"), &p.items[0].contents);
    assert!(!l.a.join("pack").exists());
    assert!(!r.items[0].forward.stage.exists());
}
#[test]
fn undo_refuses_external_edits_and_occupied_original() {
    let l = Lab::new();
    let p = plan(&l.scope, &[l.request("pack")], Some(&l.b)).unwrap();
    let mut s = l.state();
    execute(&p, &mut s, &AtomicBool::new(false), |_| {}).unwrap();
    fs::write(l.a.join("pack"), "occupied").unwrap();
    assert!(undo_latest(&l.app, &mut s, &AtomicBool::new(false), |_| {}).is_err());
    fs::remove_file(l.a.join("pack")).unwrap();
    fs::write(l.b.join("pack/extra"), "external").unwrap();
    assert!(undo_latest(&l.app, &mut s, &AtomicBool::new(false), |_| {}).is_err());
    assert!(l.b.join("pack/extra").exists());
}
#[test]
fn cancellation_is_persistent_and_can_resume_or_finish_untouched_items() {
    let l = Lab::new();
    let p = plan(&l.scope, &[l.request("pack")], Some(&l.b)).unwrap();
    let mut s = l.state();
    let r = execute(&p, &mut s, &AtomicBool::new(true), |_| {}).unwrap();
    assert!(r.pending());
    assert!(blocked(&l.app).unwrap());
    let r = recover(&l.app, &r.id, &mut s, &AtomicBool::new(false), |_| {}).unwrap();
    assert!(!r.pending());
    let p = plan(&l.scope, &[l.request("other")], Some(&l.b)).unwrap();
    let r = execute(&p, &mut s, &AtomicBool::new(true), |_| {}).unwrap();
    let r = finish_pending(&l.app, &r.id, &mut s).unwrap();
    assert!(!r.pending());
    assert!(l.a.join("other").exists());
}
#[test]
fn recycle_failure_never_deletes_source_and_stops_later_items() {
    let l = Lab::new();
    let p = plan(&l.scope, &[l.request("first"), l.request("second")], None).unwrap();
    let mut s = l.state();
    let r = execute_with(&p, &mut s, &AtomicBool::new(false), |_| {}, &RefuseRecycle).unwrap();
    assert!(r.pending());
    assert_eq!(r.completed(), 0);
    assert!(l.a.join("first").exists());
    assert!(l.a.join("second").exists());
    assert_eq!(r.items[1].forward.phase, Phase::Pending);
}
fn write_record(l: &Lab, r: &Record) {
    wotr_portrait_manager::storage::write_json(
        &l.app.join("source-history").join(format!("{}.json", r.id)),
        r,
    )
    .unwrap();
}
#[test]
fn recover_rename_after_crash_and_repeat_state_sync_is_idempotent() {
    let l = Lab::new();
    let p = plan(&l.scope, &[l.request("pack")], Some(&l.b)).unwrap();
    let mut s = l.state();
    let mut r = execute(&p, &mut s, &AtomicBool::new(true), |_| {}).unwrap();
    r.items[0].forward.phase = Phase::Renaming;
    r.synced = false;
    write_record(&l, &r);
    fs::rename(l.a.join("pack"), l.b.join("pack")).unwrap();
    let r = recover(&l.app, &r.id, &mut s, &AtomicBool::new(false), |_| {}).unwrap();
    assert!(!r.pending());
    assert_eq!(s.assets[0].source_id, "b");
    sync_pending(&l.app, &mut s).unwrap();
    assert_eq!(s.assets.len(), 1);
}
#[test]
fn recover_partial_copy_and_cleanup_without_removing_external_content() {
    let l = Lab::new();
    let p = plan(&l.scope, &[l.request("pack")], Some(&l.b)).unwrap();
    let mut s = l.state();
    let mut r = execute(&p, &mut s, &AtomicBool::new(true), |_| {}).unwrap();
    r.items[0].forward.phase = Phase::Copying;
    let stage = r.items[0].forward.stage.clone();
    write_record(&l, &r);
    fs::create_dir(&stage).unwrap();
    let bytes = fs::read(l.a.join("pack/Medium.png")).unwrap();
    fs::write(stage.join("Medium.png"), &bytes[..10]).unwrap();
    let r = recover_with(
        &l.app,
        &r.id,
        &mut s,
        &AtomicBool::new(false),
        |_| {},
        &CopyBackend,
    )
    .unwrap();
    assert!(!r.pending(), "{}", r.message);
    assert_no_source_change(&l.b.join("pack"), &p.items[0].contents);
}
#[test]
fn cleanup_recovery_refuses_unrelated_files_and_changed_destination() {
    let l = Lab::new();
    let p = plan(&l.scope, &[l.request("pack")], Some(&l.b)).unwrap();
    let mut s = l.state();
    let mut r = execute(&p, &mut s, &AtomicBool::new(true), |_| {}).unwrap();
    fs::create_dir(l.b.join("pack")).unwrap();
    fs::copy(l.a.join("pack/Medium.png"), l.b.join("pack/Medium.png")).unwrap();
    r.items[0].forward.phase = Phase::Cleaning;
    write_record(&l, &r);
    fs::write(l.a.join("pack/external"), "keep").unwrap();
    let r = recover(&l.app, &r.id, &mut s, &AtomicBool::new(false), |_| {}).unwrap();
    assert!(r.pending());
    assert!(l.a.join("pack/external").exists());
    fs::remove_file(l.a.join("pack/external")).unwrap();
    let r = recover(&l.app, &r.id, &mut s, &AtomicBool::new(false), |_| {}).unwrap();
    assert!(!r.pending());
}
#[test]
fn scanner_excludes_source_staging_and_journals() {
    let l = Lab::new();
    l.asset("visible");
    l.asset("hidden");
    fs::rename(l.a.join("hidden"), l.a.join(".wpm-source-hidden")).unwrap();
    assert_eq!(l.assets().len(), 1);
}

#[test]
fn queued_deployment_keeps_target_and_conflict_after_move_and_is_removed_after_delete() {
    let l = Lab::new();
    let request = l.request("pack");
    let mut s = l.state();
    let mut queue = vec![DeploymentRequest {
        asset: request.asset.clone(),
        target: TargetSpec {
            kind: TargetKind::Npc,
            name: "chosen".into(),
        },
        conflict: Conflict::Overwrite,
    }];
    let p = plan(&l.scope, &[request], Some(&l.b)).unwrap();
    let r = execute(&p, &mut s, &AtomicBool::new(false), |_| {}).unwrap();
    update_queue(&mut queue, &r.changes(), &s);
    assert_eq!(queue[0].asset.source_id, "b");
    assert_eq!(queue[0].target.name, "chosen");
    assert_eq!(queue[0].conflict, Conflict::Overwrite);
    let changes = vec![(l.b.join("pack"), None)];
    apply_changes(&mut s, &changes);
    update_queue(&mut queue, &changes, &s);
    assert!(queue.is_empty());
    assert!(s.assets.is_empty());
}

#[test]
fn failed_recycle_can_be_closed_without_removing_any_files() {
    let l = Lab::new();
    let p = plan(&l.scope, &[l.request("pack")], None).unwrap();
    let mut s = l.state();
    let r = execute_with(&p, &mut s, &AtomicBool::new(false), |_| {}, &RefuseRecycle).unwrap();
    let r = finish_pending(&l.app, &r.id, &mut s).unwrap();
    assert!(!r.pending());
    assert_no_source_change(&l.a.join("pack"), &p.items[0].contents);
}

#[test]
fn cropped_asset_can_be_edited_after_move_with_portable_and_legacy_recipe() {
    use wotr_portrait_manager::{imaging, storage};
    let l = Lab::new();
    let original = l.a.join("original.png");
    image::RgbImage::new(30, 40).save(&original).unwrap();
    let output = imaging::create_portrait(
        &l.app,
        "crop",
        &CropRecipe {
            original,
            frames: [CropFrame::default(); 3],
        },
    )
    .unwrap();
    let portable: CropRecipe = storage::read_json(&output.join("recipe.json")).unwrap();
    assert!(portable.original.is_relative());
    let dest = l.b.join("relocated");
    fs::rename(&output, &dest).unwrap();
    let loaded = imaging::load_recipe(&dest.join("recipe.json")).unwrap();
    assert!(loaded.original.is_file());
    let legacy = CropRecipe {
        original: output.join("original.source"),
        frames: portable.frames,
    };
    storage::write_json(&dest.join("recipe.json"), &legacy).unwrap();
    let loaded = imaging::load_recipe(&dest.join("recipe.json")).unwrap();
    assert_eq!(loaded.original, dest.join("original.source"));
    assert!(
        imaging::create_portrait(&l.app, "edited", &loaded)
            .unwrap()
            .join("Small.png")
            .exists()
    );
}

#[test]
fn partial_batch_preserves_completed_items_and_syncs_only_their_paths() {
    let l = Lab::new();
    let p = plan(
        &l.scope,
        &[l.request("first"), l.request("second")],
        Some(&l.b),
    )
    .unwrap();
    let mut s = l.state();
    let r = execute(&p, &mut s, &AtomicBool::new(false), |message| {
        if message.starts_with("2 /") {
            fs::write(l.b.join("second"), "external collision").unwrap();
        }
    })
    .unwrap();
    assert!(r.pending());
    assert_eq!(r.completed(), 1);
    assert!(l.b.join("first").is_dir());
    assert!(l.a.join("second").is_dir());
    assert!(s.assets.iter().any(|a| a.source_id == "b"));
    assert!(s.assets.iter().any(|a| a.source_id == "a"));
    assert_eq!(
        fs::read_to_string(l.b.join("second")).unwrap(),
        "external collision"
    );
}

#[cfg(windows)]
#[test]
fn locked_source_prevents_preview_execution_without_mutating_anything() {
    use std::os::windows::fs::OpenOptionsExt;
    let l = Lab::new();
    let p = plan(&l.scope, &[l.request("pack")], Some(&l.b)).unwrap();
    let mut s = l.state();
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(l.a.join("pack/Medium.png"))
        .unwrap();
    assert!(execute(&p, &mut s, &AtomicBool::new(false), |_| {}).is_err());
    assert!(!l.b.join("pack").exists());
    drop(lock);
    assert_no_source_change(&l.a.join("pack"), &p.items[0].contents);
}

#[test]
fn moving_hardlinked_original_does_not_rewrite_its_other_link() {
    let l = Lab::new();
    let a = l.a.join("original.png");
    image::RgbImage::new(4, 4).save(&a).unwrap();
    let elsewhere = l.a.join("alias.png");
    fs::hard_link(&a, &elsewhere).unwrap();
    let before = fs::read(&elsewhere).unwrap();
    let mut s = l.state();
    let asset = s.assets.iter().find(|x| x.path == a).unwrap().clone();
    let p = plan(
        &l.scope,
        &[Request {
            asset,
            name: NameChoice::Skip,
        }],
        Some(&l.b),
    )
    .unwrap();
    let r = execute_with(&p, &mut s, &AtomicBool::new(false), |_| {}, &CopyBackend).unwrap();
    assert!(!r.pending());
    assert_eq!(fs::read(elsewhere).unwrap(), before);
    assert!(!a.exists());
    assert_eq!(fs::read(l.b.join("original.png")).unwrap(), before);
}

#[test]
fn ordinary_and_verbatim_paths_have_the_same_scope_without_prefix_collisions() {
    assert!(within(
        Path::new(r"\\?\C:\source\pack"),
        Path::new(r"C:\source")
    ));
    assert!(within(
        Path::new(r"\\?\UNC\server\share\pack"),
        Path::new(r"\\server\share")
    ));
    assert!(!within(
        Path::new(r"C:\sources-other\pack"),
        Path::new(r"C:\sources")
    ));
    assert_eq!(
        relocated(
            Path::new(r"C:\source\a.png"),
            Path::new(r"C:\source\a.png"),
            Path::new(r"D:\dest\a.png")
        )
        .unwrap(),
        Path::new(r"D:\dest\a.png")
    );
}

#[test]
fn completed_recycle_removes_mappings_and_preserves_partial_batch_results() {
    struct Bin(PathBuf);
    impl FileBackend for Bin {
        fn recycle(&self, p: &Path) -> anyhow::Result<()> {
            if p.file_name().unwrap() == "second" {
                anyhow::bail!("simulated bin error");
            }
            fs::rename(p, self.0.join(p.file_name().unwrap()))?;
            Ok(())
        }
    }
    let l = Lab::new();
    let first = l.request("first");
    let second = l.request("second");
    let mut s = l.state();
    s.mappings.push(Mapping {
        asset_id: first.asset.id.clone(),
        target: TargetSpec::default(),
    });
    let bin = l._temp.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let p = plan(&l.scope, &[first, second], None).unwrap();
    let r = execute_with(
        &p,
        &mut s,
        &AtomicBool::new(false),
        |_| {},
        &Bin(bin.clone()),
    )
    .unwrap();
    assert!(r.pending());
    assert_eq!(r.completed(), 1);
    assert_eq!(s.assets.len(), 1);
    assert!(s.mappings.is_empty());
    assert!(bin.join("first").exists());
    assert!(l.a.join("second").exists());
}

#[test]
fn undo_allows_new_sources_and_removed_source_errors_do_not_block_the_app() {
    let l = Lab::new();
    let p = plan(&l.scope, &[l.request("pack")], Some(&l.b)).unwrap();
    let mut s = l.state();
    execute(&p, &mut s, &AtomicBool::new(false), |_| {}).unwrap();
    s.sources.retain(|r| r.id != "a");
    assert!(undo_latest(&l.app, &mut s, &AtomicBool::new(false), |_| {}).is_err());
    assert!(!blocked(&l.app).unwrap());
    s.sources.push(SourceRoot {
        id: "readded".into(),
        path: l.a.clone(),
    });
    let extra = l._temp.path().join("extra");
    fs::create_dir(&extra).unwrap();
    s.sources.push(SourceRoot {
        id: "new".into(),
        path: extra,
    });
    let r = undo_latest(&l.app, &mut s, &AtomicBool::new(false), |_| {}).unwrap();
    assert!(!r.pending(), "{}", r.message);
    assert_eq!(s.assets[0].source_id, "readded");
    assert!(l.a.join("pack").exists());
}

struct Lab {
    _temp: TempDir,
    app: PathBuf,
    a: PathBuf,
    b: PathBuf,
    scope: Scope,
}
impl Lab {
    fn new() -> Self {
        let t = tempfile::tempdir().unwrap();
        let app = t.path().join("app");
        let a = t.path().join("a");
        let b = t.path().join("b");
        for p in [&app, &a, &b] {
            fs::create_dir_all(p).unwrap();
        }
        let roots = vec![
            SourceRoot {
                id: "a".into(),
                path: a.clone(),
            },
            SourceRoot {
                id: "b".into(),
                path: b.clone(),
            },
        ];
        let scope = Scope::new(&app, &roots);
        Self {
            _temp: t,
            app,
            a,
            b,
            scope,
        }
    }
    fn asset(&self, name: &str) -> PortraitAsset {
        let path = self.a.join(name);
        fs::create_dir_all(&path).unwrap();
        image::RgbImage::new(3, 4)
            .save(path.join("Medium.png"))
            .unwrap();
        self.assets()
            .into_iter()
            .find(|a| key(&a.path) == key(&path))
            .unwrap()
    }
    fn assets(&self) -> Vec<PortraitAsset> {
        scan::scan(
            &self.scope.roots,
            &[],
            &self.app.join("thumbnails"),
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap()
        .assets
    }
    fn request(&self, name: &str) -> Request {
        Request {
            asset: self.asset(name),
            name: NameChoice::Skip,
        }
    }
}
fn assert_no_source_change(path: &Path, contents: &Snapshot) {
    assert_eq!(&snapshot(path).unwrap(), contents);
}

#[test]
fn preview_contains_entire_tree_and_collapses_nested_selection() {
    let l = Lab::new();
    let p = l.request("pack");
    let c = l.request("pack/Old Version");
    fs::write(l.a.join("pack/readme.txt"), "included").unwrap();
    let plan = plan(&l.scope, &[c, p], Some(&l.b)).unwrap();
    assert_eq!(plan.items.len(), 1);
    assert_eq!(plan.items[0].included.len(), 2);
    assert_eq!(plan.items[0].contents.files(), 3);
    assert!(
        plan.items[0]
            .contents
            .0
            .iter()
            .any(|e| e.relative == Path::new("readme.txt"))
    );
}
#[test]
fn preview_protects_roots_nested_roots_internal_and_self() {
    let mut l = Lab::new();
    let root = l.request("");
    assert!(plan(&l.scope, &[root], Some(&l.b)).is_err());
    let p = l.request("pack");
    let child = l.a.join("pack/child");
    fs::create_dir(&child).unwrap();
    assert!(plan(&l.scope, std::slice::from_ref(&p), Some(&child)).is_err());
    l.scope.roots.push(SourceRoot {
        id: "nested".into(),
        path: child,
    });
    assert!(plan(&l.scope, &[p], Some(&l.b)).is_err());
    l.scope.roots.push(SourceRoot {
        id: "all".into(),
        path: l._temp.path().into(),
    });
    assert!(l.scope.destination(&l.app).is_err());
    fs::create_dir(l.app.join("library")).unwrap();
    assert!(l.scope.destination(&l.app.join("library")).is_ok());
}
#[test]
fn conflicts_skip_rename_number_and_compare_case() {
    let l = Lab::new();
    let mut r = l.request("pack");
    fs::create_dir(l.b.join("PACK")).unwrap();
    assert!(plan(&l.scope, &[r.clone()], Some(&l.b)).unwrap().items[0].skip);
    r.name = NameChoice::Numbered;
    assert_eq!(
        plan(&l.scope, &[r.clone()], Some(&l.b)).unwrap().items[0]
            .to
            .as_ref()
            .unwrap()
            .file_name()
            .unwrap(),
        "pack (2)"
    );
    r.name = NameChoice::Rename("custom".into());
    assert!(!plan(&l.scope, &[r.clone()], Some(&l.b)).unwrap().items[0].skip);
    r.name = NameChoice::Rename("../escape".into());
    assert!(plan(&l.scope, &[r], Some(&l.b)).is_err());
}
#[test]
fn preview_rejects_external_changes_and_new_destination_entries() {
    let l = Lab::new();
    let r = l.request("pack");
    let p = plan(&l.scope, &[r], Some(&l.b)).unwrap();
    validate(&p).unwrap();
    fs::write(l.b.join("new.txt"), "x").unwrap();
    assert!(validate(&p).is_err());
    fs::remove_file(l.b.join("new.txt")).unwrap();
    fs::write(l.a.join("pack/new.txt"), "x").unwrap();
    assert!(validate(&p).is_err());
}
#[test]
fn creating_folders_obeys_source_scope_and_reserved_names() {
    let l = Lab::new();
    assert!(l.scope.create_directory(&l.b, "中文分類").unwrap().is_dir());
    assert!(l.scope.create_directory(&l.b, "中文分類").is_err());
    assert!(
        l.scope
            .create_directory(&l.b, ".wpm-source-hidden")
            .is_err()
    );
    assert!(l.scope.create_directory(l._temp.path(), "outside").is_err());
    assert_eq!(l.scope.directories(&l.b).unwrap().len(), 1);
    let contents = snapshot(&l.b).unwrap();
    assert_no_source_change(&l.b, &contents);
}
