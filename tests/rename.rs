use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use wotr_portrait_manager::{
    deploy,
    model::*,
    rename::{self, Item},
    scan, source_ops, storage,
};

fn lab() -> (tempfile::TempDir, PathBuf, AppState) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("source");
    let app = dir.path().join("app");
    fs::create_dir_all(root.join("分類/肖像")).unwrap();
    for slot in Slot::ALL {
        image::RgbImage::new(6, 8)
            .save(root.join("分類/肖像").join(slot.name()))
            .unwrap();
    }
    let mut state = AppState {
        sources: vec![SourceRoot {
            id: "s".into(),
            path: root,
        }],
        game_data: dir.path().join("game"),
        ..Default::default()
    };
    rescan(&mut state, &app);
    (dir, app, state)
}
fn rescan(state: &mut AppState, app: &Path) {
    state.assets = scan::scan(
        &state.sources,
        &[],
        &app.join("thumbnails"),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap()
    .assets;
}
fn change(
    app: &Path,
    state: &mut AppState,
    item: Item,
    name: &str,
) -> anyhow::Result<rename::Plan> {
    let p = rename::preview(app, state, &[], item, name)?;
    rename::execute(app, state, &[], &p)?;
    Ok(p)
}

#[test]
fn category_keeps_children_targets_recipe_and_queue() {
    let (_d, app, mut s) = lab();
    let dir = s.assets[0].path.clone();
    fs::copy(dir.join("Medium.png"), dir.join("original.source")).unwrap();
    storage::write_json(
        &dir.join("recipe.json"),
        &CropRecipe {
            original: "original.source".into(),
            frames: [CropFrame::default(); 3],
        },
    )
    .unwrap();
    fs::create_dir(dir.join("alt")).unwrap();
    fs::copy(dir.join("Medium.png"), dir.join("alt/Medium.png")).unwrap();
    rescan(&mut s, &app);
    let old = s.assets[0].id.clone();
    let t = TargetSpec {
        name: "Camellia".into(),
        kind: TargetKind::Character,
    };
    s.mappings.push(Mapping {
        asset_id: old.clone(),
        target: t.clone(),
    });
    let mut q = vec![DeploymentRequest {
        asset: s.assets[0].clone(),
        target: t.clone(),
        conflict: Conflict::Skip,
    }];
    let p = rename::preview(
        &app,
        &s,
        &q,
        Item::Source(dir.parent().unwrap().into()),
        "角色",
    )
    .unwrap();
    assert_eq!(p.mappings, std::slice::from_ref(&old));
    assert_eq!(p.queued, [0]);
    rename::execute(&app, &mut s, &q, &p).unwrap();
    p.sync_queue(&s, &mut q);
    assert_eq!(q[0].target, t);
    assert_ne!(q[0].asset.id, old);
    assert_eq!(q[0].asset.id, s.mappings[0].asset_id);
    assert_eq!(s.mappings[0].target, t);
    let recipe =
        wotr_portrait_manager::imaging::load_recipe(&q[0].asset.path.join("recipe.json")).unwrap();
    assert!(recipe.original.is_file());
    let alt = s
        .assets
        .iter()
        .find(|a| a.path.ends_with("alt"))
        .unwrap()
        .path
        .clone();
    change(&app, &mut s, Item::Source(alt), "alternate").unwrap();
    rescan(&mut s, &app);
    assert!(s.assets.iter().any(|a| a.id == q[0].asset.id));
    assert!(s.assets.iter().any(|a| a.suggested.name == "alternate"));
    assert!(!s.game_data.exists());
}

#[test]
fn managed_root_is_protected_but_contents_can_be_renamed() {
    let (_d, app, mut s) = lab();
    let root = app.join("library");
    fs::create_dir_all(root.join("A")).unwrap();
    s.sources.push(SourceRoot {
        id: "managed-library".into(),
        path: root.clone(),
    });
    assert!(Item::Source(root.clone()).check(&app, &s).is_err());
    change(&app, &mut s, Item::Source(root.join("A")), "B").unwrap();
    assert!(root.join("B").exists());
}

#[test]
fn protected_roots_overlap_collision_and_stale_preview() {
    let (_d, app, mut s) = lab();
    let root = s.sources[0].path.clone();
    let dir = root.join("分類");
    let item = Item::Source(dir.clone());
    assert!(Item::Source(root.clone()).check(&app, &s).is_err());
    for invalid in ["分類", "../bad", "CON", "尾.", "a:b", ".wpm-source-test"] {
        assert!(item.destination(&app, &s, invalid).is_err());
    }
    let p = rename::preview(&app, &s, &[], item.clone(), "Other").unwrap();
    fs::create_dir(root.join("other")).unwrap();
    assert!(rename::execute(&app, &mut s, &[], &p).is_err());
    let p = rename::preview(&app, &s, &[], item.clone(), "new").unwrap();
    fs::write(dir.join("extra"), "new").unwrap();
    assert!(rename::execute(&app, &mut s, &[], &p).is_err());
    assert!(!p.to.exists());
    s.sources.push(SourceRoot {
        id: "nested".into(),
        path: dir.join("肖像"),
    });
    assert!(item.check(&app, &s).is_err());
    s.sources.pop();
    s.game_data = root.clone();
    let path = root.join("Portraits/Test");
    fs::create_dir_all(&path).unwrap();
    assert!(Item::Source(path).check(&app, &s).is_err());
    assert!(
        Item::Game(TargetSpec {
            name: "Test".into(),
            ..Default::default()
        })
        .check(&app, &s)
        .is_err()
    );
    assert!(item.check(&app, &s).is_ok());
}

#[test]
fn case_only_and_single_image_extension() {
    let (_d, app, mut s) = lab();
    let file = s.sources[0].path.join("loose.png");
    fs::copy(s.assets[0].path.join("Medium.png"), &file).unwrap();
    rescan(&mut s, &app);
    let i = Item::Source(file);
    assert!(i.destination(&app, &s, "medium").is_err());
    let plan = change(&app, &mut s, i, "LOOSE").unwrap();
    assert_eq!(plan.to.file_name().unwrap(), "LOOSE.png");
    assert!(
        s.assets
            .iter()
            .any(|a| a.path.file_name().unwrap() == "LOOSE.png")
    );
    let folder = s.sources[0].path.join("Pack");
    fs::create_dir(&folder).unwrap();
    change(&app, &mut s, Item::Source(folder), "PACK").unwrap();
}

#[test]
fn failed_state_write_retries_after_restart_without_repeating_rename() {
    let (_d, app, mut s) = lab();
    storage::write_json(&app.join("state.json"), &s).unwrap();
    let mut restart = storage::load_state(&app).unwrap();
    fs::remove_file(app.join("state.json")).unwrap();
    fs::create_dir(app.join("state.json")).unwrap();
    let item = Item::Source(s.assets[0].path.clone());
    assert!(change(&app, &mut s, item, "renamed").is_err());
    let new = s.sources[0].path.join("分類/renamed");
    assert!(new.is_dir());
    assert!(rename::ensure_ready(&app).is_err());
    fs::remove_dir(app.join("state.json")).unwrap();
    fs::create_dir(&s.assets[0].path).unwrap();
    assert!(rename::recover(&app, &mut restart).is_err());
    fs::remove_dir(&s.assets[0].path).unwrap();
    rename::recover(&app, &mut restart).unwrap().unwrap();
    assert!(rename::recover(&app, &mut restart).unwrap().is_none());
    assert_eq!(
        source_ops::key(&restart.assets[0].path),
        source_ops::key(&new)
    );
    assert_eq!(
        storage::load_state(&app).unwrap().assets[0].id,
        restart.assets[0].id
    );
}

#[cfg(windows)]
#[test]
fn locked_file_does_not_mutate_or_leave_a_pending_rename() {
    use std::os::windows::fs::OpenOptionsExt;
    let (_d, app, mut s) = lab();
    let file = s.sources[0].path.join("locked.png");
    fs::copy(s.assets[0].path.join("Medium.png"), &file).unwrap();
    rescan(&mut s, &app);
    let _lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&file)
        .unwrap();
    assert!(change(&app, &mut s, Item::Source(file.clone()), "new").is_err());
    assert!(file.exists());
    rename::ensure_ready(&app).unwrap();
}

#[test]
fn require_original_name_for_old_deploy_even_if_old_folder_is_recreated() {
    let (_d, app, mut s) = lab();
    let target = TargetSpec {
        kind: TargetKind::Character,
        name: "Alpha".into(),
    };
    let req = DeploymentRequest {
        asset: s.assets[0].clone(),
        target: target.clone(),
        conflict: Conflict::Overwrite,
    };
    let plan = deploy::plan(&s.game_data, &[req]).unwrap();
    deploy::execute(&app, &plan).unwrap();
    let p = change(&app, &mut s, Item::Game(target), "Beta").unwrap();
    assert_eq!(p.batches.len(), 1);
    assert!(
        deploy::undo_latest(&app)
            .unwrap_err()
            .to_string()
            .contains("原名")
    );
    fs::create_dir(&p.from).unwrap();
    assert!(deploy::undo_latest(&app).is_err());
    fs::remove_dir(&p.from).unwrap();
    for (old, new) in [("Beta", "Gamma"), ("Gamma", "Alpha")] {
        change(
            &app,
            &mut s,
            Item::Game(TargetSpec {
                kind: TargetKind::Character,
                name: old.into(),
            }),
            new,
        )
        .unwrap();
    }
    let image = p.from.join("Medium.png");
    let contents = fs::read(&image).unwrap();
    fs::remove_file(&image).unwrap();
    assert!(deploy::undo_latest(&app).is_err());
    assert_eq!(
        deploy::records(&app).unwrap()[0].status,
        deploy::Status::Committed
    );
    fs::write(&image, contents).unwrap();
    deploy::undo_latest(&app).unwrap();
    assert!(!image.exists());
}

#[test]
fn game_rename_updates_only_matching_targets_and_keeps_originals() {
    let (_d, app, mut s) = lab();
    let original = source_ops::snapshot(&s.sources[0].path).unwrap();
    let mut queue = vec![];
    for (i, kind) in [
        TargetKind::General,
        TargetKind::Character,
        TargetKind::Npc,
        TargetKind::Character,
    ]
    .into_iter()
    .enumerate()
    {
        let t = TargetSpec {
            kind,
            name: "Alice".into(),
        };
        let dest = deploy::target_path(&s.game_data, &t).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::copy(s.assets[0].path.join("Medium.png"), dest.join("Medium.png")).unwrap();
        s.mappings.push(Mapping {
            asset_id: format!("asset{i}"),
            target: t.clone(),
        });
        queue.push(DeploymentRequest {
            asset: s.assets[0].clone(),
            target: t,
            conflict: Conflict::Overwrite,
        });
    }
    let item = Item::Game(queue[1].target.clone());
    assert!(
        item.destination(&app, &s, "CustomNpcPortraits - Beth")
            .is_err()
    );
    let p = rename::preview(&app, &s, &queue, item, "貝絲").unwrap();
    assert_eq!(p.mappings, ["asset1", "asset3"]);
    assert_eq!(p.queued, [1, 3]);
    let before = source_ops::snapshot(&p.from).unwrap();
    rename::execute(&app, &mut s, &queue, &p).unwrap();
    p.sync_queue(&s, &mut queue);
    assert_eq!(source_ops::snapshot(&p.to).unwrap(), before);
    assert_eq!(source_ops::snapshot(&s.sources[0].path).unwrap(), original);
    assert!(p.to.ends_with("CustomNpcPortraits - 貝絲"));
    let saved = storage::load_state(&app).unwrap();
    for (i, name) in ["Alice", "貝絲", "Alice", "貝絲"].into_iter().enumerate() {
        assert_eq!(saved.mappings[i].target.name, name);
        assert_eq!(queue[i].target.name, name);
    }
    let newplan = deploy::plan(&s.game_data, &queue[1..2]).unwrap();
    assert!(
        newplan
            .files
            .iter()
            .all(|f| source_ops::within(&f.dest, &p.to))
    );
    for i in [0, 2] {
        change(&app, &mut s, Item::Game(queue[i].target.clone()), "X").unwrap();
    }
    assert!(s.game_data.join("Portraits/X/Medium.png").exists());
    assert!(s.game_data.join("Portraits - Npc/X/Medium.png").exists());
}

#[test]
fn move_child_renamed_multiple_times_can_return_to_original() {
    let (_d, app, mut s) = lab();
    let dest = s.sources[0].path.join("dest");
    fs::create_dir(&dest).unwrap();
    fs::create_dir(s.assets[0].path.join("alt")).unwrap();
    let plan = source_ops::plan(
        &source_ops::Scope::new(&app, &s.sources),
        &[source_ops::Request {
            asset: s.assets[0].clone(),
            name: source_ops::NameChoice::Skip,
        }],
        Some(&dest),
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    source_ops::execute(&plan, &mut s, &cancel, |_| {}).unwrap();
    let mut path = s.assets[0].path.join("alt");
    for name in ["B", "C", "alt"] {
        path = change(&app, &mut s, Item::Source(path), name).unwrap().to;
    }
    source_ops::undo_latest(&app, &mut s, &cancel, |_| {}).unwrap();
    assert!(s.assets[0].path.join("alt").is_dir());
}

#[test]
fn require_original_parent_for_move_undo() {
    let (_d, app, mut s) = lab();
    let dest = s.sources[0].path.join("dest");
    fs::create_dir(&dest).unwrap();
    let plan = source_ops::plan(
        &source_ops::Scope::new(&app, &s.sources),
        &[source_ops::Request {
            asset: s.assets[0].clone(),
            name: source_ops::NameChoice::Skip,
        }],
        Some(&dest),
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    source_ops::execute(&plan, &mut s, &cancel, |_| {}).unwrap();
    let p = change(&app, &mut s, Item::Source(dest), "new").unwrap();
    assert!(
        source_ops::undo_latest(&app, &mut s, &cancel, |_| {})
            .unwrap_err()
            .to_string()
            .contains("原名")
    );
    change(&app, &mut s, Item::Source(p.to), "dest").unwrap();
    source_ops::undo_latest(&app, &mut s, &cancel, |_| {}).unwrap();
    assert!(s.sources[0].path.join("分類/肖像").is_dir());
}
