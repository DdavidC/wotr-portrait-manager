use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use tempfile::TempDir;
use wotr_portrait_manager::{
    deploy::{self, Action, Status},
    imaging,
    model::*,
    scan, storage,
};

fn png(path: &Path, color: u8) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    RgbImage::from_pixel(20, 30, Rgb([color, 70, 90]))
        .save_with_format(path, ImageFormat::Png)
        .unwrap();
}
fn trio(path: &Path, color: u8) {
    for slot in Slot::ALL {
        png(&path.join(slot.name()), color);
    }
}
fn source(path: &Path) -> SourceRoot {
    SourceRoot {
        id: "source".into(),
        path: path.to_path_buf(),
    }
}
fn scanned(path: &Path, cache: &Path) -> Vec<PortraitAsset> {
    scan::scan(&[source(path)], &[], cache, &AtomicBool::new(false), |_| {})
        .unwrap()
        .assets
}
fn request(asset: PortraitAsset, kind: TargetKind, name: &str) -> DeploymentRequest {
    DeploymentRequest {
        asset,
        target: TargetSpec {
            kind,
            name: name.into(),
        },
        conflict: Conflict::Overwrite,
    }
}
struct Lab {
    _temp: TempDir,
    source: PathBuf,
    root: PathBuf,
    app: PathBuf,
    asset: PortraitAsset,
}
impl Lab {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let root = temp.path().join("game");
        let app = temp.path().join("app");
        trio(&source.join("pack"), 10);
        let asset = scanned(&source, &app.join("cache")).remove(0);
        Self {
            _temp: temp,
            source,
            root,
            app,
            asset,
        }
    }
    fn req(&self) -> DeploymentRequest {
        request(self.asset.clone(), TargetKind::Character, "骑士指挥官")
    }
    fn dest(&self) -> PathBuf {
        deploy::target_path(&self.root, &self.req().target).unwrap()
    }
}

#[test]
fn scanner_handles_variants_partial_sets_loose_files_and_case() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("src");
    trio(&src.join("Portraits/CustomNpcPortraits - Arueshalae"), 10);
    trio(
        &src.join("Portraits/CustomNpcPortraits - Arueshalae/Old Version"),
        20,
    );
    png(&src.join("Portraits - Npc/Aranka/mEdIuM.PnG"), 30);
    png(&src.join("painting.png"), 40);
    fs::write(src.join("__folder_managed_by_vortex"), "ignored").unwrap();
    let assets = scanned(&src, &t.path().join("cache"));
    assert_eq!(assets.len(), 4);
    let old = assets
        .iter()
        .find(|a| a.label.contains("Old Version"))
        .unwrap();
    assert_eq!(old.suggested.name, "Arueshalae");
    assert_eq!(
        old.slots[0].as_ref().unwrap().path.parent().unwrap(),
        old.path
    );
    let npc = assets
        .iter()
        .find(|a| a.suggested.kind == TargetKind::Npc)
        .unwrap();
    assert_eq!(npc.suggested.name, "Aranka");
    assert!(npc.slots[1].is_some());
    assert!(npc.slots[0].is_none());
    assert_eq!(assets.iter().filter(|a| a.is_original()).count(), 1);
}
#[test]
fn nested_sources_are_deduplicated_and_offline_cache_survives() {
    let lab = Lab::new();
    let sources = [
        source(&lab.source),
        SourceRoot {
            id: "nested".into(),
            path: lab.source.join("pack"),
        },
    ];
    let result = scan::scan(
        &sources,
        &[],
        &lab.app.join("cache"),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    assert_eq!(result.assets.len(), 1);
    fs::rename(&lab.source, lab.source.with_extension("offline")).unwrap();
    let offline = scan::scan(
        &[source(&lab.source)],
        &result.assets,
        &lab.app.join("cache"),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    assert_eq!(offline.assets.len(), 1);
    assert!(!offline.assets[0].online);
    assert!(offline.assets[0].thumbnail.as_ref().unwrap().exists());
}
#[test]
fn cancelled_scan_does_not_publish_partial_results() {
    let lab = Lab::new();
    assert!(
        scan::scan(
            &[source(&lab.source)],
            &[],
            &lab.app.join("cache"),
            &AtomicBool::new(true),
            |_| {}
        )
        .is_err()
    );
}
#[test]
fn all_target_rules_and_invalid_names() {
    let lab = Lab::new();
    for (kind, relative) in [
        (TargetKind::General, "Portraits/測試"),
        (TargetKind::Character, "Portraits/CustomNpcPortraits - 測試"),
        (TargetKind::Npc, "Portraits - Npc/測試"),
    ] {
        assert_eq!(
            deploy::target_path(
                &lab.root,
                &TargetSpec {
                    kind,
                    name: "測試".into()
                }
            )
            .unwrap(),
            lab.root.join(relative)
        );
    }
    for name in [
        "",
        "..",
        "../outside",
        "a\\b",
        "CON",
        "NUL.png",
        "COM1",
        "LPT²",
        "name.",
        " name",
        "name ",
        "a:b",
    ] {
        assert!(storage::validate_name(name).is_err(), "{name}");
    }
    assert!(
        deploy::target_path(
            &lab.root,
            &TargetSpec {
                kind: TargetKind::General,
                name: "customnpcportraits - bad".into()
            }
        )
        .is_err()
    );
}
#[test]
fn mismatched_format_requires_explicit_conversion_and_corrupt_is_blocked() {
    let lab = Lab::new();
    let file = lab.source.join("pack/Fulllength.png");
    RgbImage::from_pixel(25, 25, Rgb([10u8, 20, 30]))
        .save_with_format(&file, ImageFormat::Jpeg)
        .unwrap();
    let asset = scanned(&lab.source, &lab.app.join("cache")).remove(0);
    assert!(!asset.slots[0].as_ref().unwrap().png);
    assert!(
        deploy::plan(
            &lab.root,
            &[request(asset.clone(), TargetKind::General, "test")]
        )
        .is_err()
    );
    let converted = imaging::normalize_asset(&lab.app, &asset).unwrap();
    assert!(
        imaging::decode(&converted.join("Fulllength.png"))
            .unwrap()
            .1
    );
    assert!(!imaging::decode(&file).unwrap().1); // Source was untouched.
    fs::write(&file, b"broken").unwrap();
    assert!(imaging::normalize_asset(&lab.app, &asset).is_err());
}
#[test]
fn npc_needs_medium_only_and_preserves_optional_existing_files() {
    let lab = Lab::new();
    let mut req = request(lab.asset.clone(), TargetKind::Npc, "Aranka");
    req.asset.slots[0] = None;
    req.asset.slots[2] = None;
    let dest = deploy::target_path(&lab.root, &req.target).unwrap();
    png(&dest.join("Small.png"), 90);
    let plan = deploy::plan(&lab.root, &[req.clone()]).unwrap();
    assert_eq!(plan.changes(), 1);
    assert!(plan.files.iter().any(|f| f.action == Action::Keep));
    let before = storage::hash_file(&dest.join("Small.png")).unwrap();
    deploy::execute(&lab.app, &plan).unwrap();
    assert_eq!(storage::hash_file(&dest.join("Small.png")).unwrap(), before);
    req.target.kind = TargetKind::General;
    assert!(deploy::plan(&lab.root, &[req]).is_err());
}
#[test]
fn create_and_undo_leave_source_unchanged() {
    let lab = Lab::new();
    let before = storage::hash_file(&lab.source.join("pack/Medium.png")).unwrap();
    let plan = deploy::plan(&lab.root, &[lab.req()]).unwrap();
    assert_eq!(plan.changes(), 3);
    let r = deploy::execute(&lab.app, &plan).unwrap();
    assert_eq!(r.status, Status::Committed);
    assert!(lab.dest().join("Medium.png").exists());
    assert_eq!(
        deploy::undo_latest(&lab.app).unwrap().status,
        Status::Undone
    );
    assert!(!lab.dest().join("Medium.png").exists());
    assert_eq!(
        storage::hash_file(&lab.source.join("pack/Medium.png")).unwrap(),
        before
    );
}
#[test]
fn overwrite_backup_is_exact_and_does_not_modify_hardlink_source() {
    let lab = Lab::new();
    fs::create_dir_all(lab.dest()).unwrap();
    let other = lab.source.join("vortex-original.png");
    png(&other, 80);
    fs::hard_link(&other, lab.dest().join("Medium.png")).unwrap();
    let before = storage::hash_file(&other).unwrap();
    let plan = deploy::plan(&lab.root, &[lab.req()]).unwrap();
    let r = deploy::execute(&lab.app, &plan).unwrap();
    assert!(r.files.iter().any(|f| f.backup.is_some()));
    assert_eq!(storage::hash_file(&other).unwrap(), before);
    deploy::undo_latest(&lab.app).unwrap();
    assert_eq!(
        storage::hash_file(&lab.dest().join("Medium.png")).unwrap(),
        before
    );
}
#[test]
fn conflicts_skip_whole_group_and_identical_files_are_noops() {
    let lab = Lab::new();
    png(&lab.dest().join("Medium.png"), 90);
    let mut req = lab.req();
    req.conflict = Conflict::Skip;
    let plan = deploy::plan(&lab.root, &[req]).unwrap();
    assert_eq!(plan.changes(), 0);
    assert_eq!(
        plan.files
            .iter()
            .filter(|f| f.action == Action::Skip)
            .count(),
        3
    );
    trio(&lab.dest(), 10);
    let plan = deploy::plan(&lab.root, &[lab.req()]).unwrap();
    assert_eq!(plan.changes(), 0);
    assert!(plan.files.iter().all(|f| f.action == Action::Same));
}
#[test]
fn duplicated_targets_and_same_source_target_are_rejected() {
    let lab = Lab::new();
    assert!(deploy::plan(&lab.root, &[lab.req(), lab.req()]).is_err());
    let mut req = lab.req();
    req.target = TargetSpec {
        kind: TargetKind::General,
        name: "pack".into(),
    };
    let root = lab.source.parent().unwrap();
    let identical = root.join("Portraits/pack");
    trio(&identical, 10);
    req.asset = scanned(&root.join("Portraits"), &lab.app.join("cache")).remove(0);
    assert!(deploy::plan(root, &[req]).is_err());
}
#[test]
fn stale_source_or_target_invalidates_preview_before_any_writes() {
    let lab = Lab::new();
    let plan = deploy::plan(&lab.root, &[lab.req()]).unwrap();
    png(&lab.source.join("pack/Small.png"), 90);
    assert!(deploy::execute(&lab.app, &plan).is_err());
    assert!(!lab.dest().exists());
    let plan = deploy::plan(&lab.root, &[lab.req()]).unwrap();
    png(&lab.dest().join("Small.png"), 80);
    assert!(deploy::execute(&lab.app, &plan).is_err());
    assert!(!lab.dest().join("Medium.png").exists());
}
#[test]
fn external_edit_blocks_undo_without_partial_restore_and_can_be_retried() {
    let lab = Lab::new();
    let plan = deploy::plan(&lab.root, &[lab.req()]).unwrap();
    let r = deploy::execute(&lab.app, &plan).unwrap();
    png(&lab.dest().join("Medium.png"), 99);
    assert!(deploy::undo_latest(&lab.app).is_err());
    assert!(lab.dest().join("Small.png").exists());
    let history = deploy::records(&lab.app).unwrap();
    assert_eq!(history[0].status, Status::Conflict);
    assert!(deploy::execute(&lab.app, &plan).is_err());
    fs::copy(
        lab.source.join("pack/Medium.png"),
        lab.dest().join("Medium.png"),
    )
    .unwrap();
    assert_eq!(
        deploy::recover(&lab.app, &r.id).unwrap().status,
        Status::Undone
    );
}
#[test]
fn successive_deployments_undo_in_exact_reverse_order() {
    let lab = Lab::new();
    let first = deploy::execute(&lab.app, &deploy::plan(&lab.root, &[lab.req()]).unwrap()).unwrap();
    trio(&lab.source.join("pack"), 80);
    let second =
        deploy::execute(&lab.app, &deploy::plan(&lab.root, &[lab.req()]).unwrap()).unwrap();
    assert!(second.timestamp > first.timestamp);
    assert_eq!(deploy::undo_latest(&lab.app).unwrap().id, second.id);
    assert_eq!(deploy::undo_latest(&lab.app).unwrap().id, first.id);
    assert!(!lab.dest().join("Medium.png").exists());
}
#[test]
fn interrupted_apply_recovers_from_hashes_not_write_flags() {
    let lab = Lab::new();
    trio(&lab.dest(), 90);
    let before = storage::hash_file(&lab.dest().join("Medium.png")).unwrap();
    let mut record =
        deploy::execute(&lab.app, &deploy::plan(&lab.root, &[lab.req()]).unwrap()).unwrap();
    // Model a crash after one replacement: other files still have their old bytes.
    for f in record.files.iter().skip(1) {
        fs::copy(f.backup.as_ref().unwrap(), &f.planned.dest).unwrap();
    }
    record.status = Status::Applying;
    storage::write_json(
        &lab.app.join("history").join(&record.id).join("record.json"),
        &record,
    )
    .unwrap();
    let restored = deploy::recover(&lab.app, &record.id).unwrap();
    assert_eq!(restored.status, Status::RolledBack);
    assert_eq!(
        storage::hash_file(&lab.dest().join("Medium.png")).unwrap(),
        before
    );
}
#[test]
fn variant_marker_blocks_root_install_and_is_rechecked_after_preview() {
    let lab = Lab::new();
    fs::create_dir_all(lab.dest()).unwrap();
    let plan = deploy::plan(&lab.root, &[lab.req()]).unwrap();
    fs::write(lab.dest().join("Old Version.current"), "").unwrap();
    assert!(deploy::plan(&lab.root, &[lab.req()]).is_err());
    assert!(deploy::execute(&lab.app, &plan).is_err());
    fs::remove_file(lab.dest().join("Old Version.current")).unwrap();
    fs::write(lab.dest().join("root.current"), "").unwrap();
    assert!(deploy::plan(&lab.root, &[lab.req()]).is_ok());
}
#[test]
fn crop_exports_exact_png_sizes_and_preserves_independent_frames() {
    let t = tempfile::tempdir().unwrap();
    let original = t.path().join("art.png");
    let image = RgbImage::from_fn(400, 600, |x, _| {
        if x < 200 {
            Rgb([255u8, 0, 0])
        } else {
            Rgb([0u8, 0, 255])
        }
    });
    image.save(&original).unwrap();
    let frames = [
        CropFrame {
            x: 0.15,
            y: 0.5,
            zoom: 4.0,
        },
        CropFrame {
            x: 0.85,
            y: 0.5,
            zoom: 4.0,
        },
        CropFrame::default(),
    ];
    let output = imaging::create_portrait(
        t.path(),
        "測試肖像",
        &CropRecipe {
            original: original.clone(),
            frames,
        },
    )
    .unwrap();
    for slot in Slot::ALL {
        let (img, png) = imaging::decode(&output.join(slot.name())).unwrap();
        assert!(png);
        assert_eq!((img.width(), img.height()), slot.size());
    }
    let left = imaging::decode(&output.join("Fulllength.png"))
        .unwrap()
        .0
        .to_rgb8();
    let right = imaging::decode(&output.join("Medium.png"))
        .unwrap()
        .0
        .to_rgb8();
    assert_eq!(*left.get_pixel(100, 100), Rgb([255, 0, 0]));
    assert_eq!(*right.get_pixel(100, 100), Rgb([0, 0, 255]));
    let portable: CropRecipe = storage::read_json(&output.join("recipe.json")).unwrap();
    assert!(portable.original.is_relative());
    let stored = imaging::load_recipe(&output.join("recipe.json")).unwrap();
    assert_eq!(
        storage::hash_file(&stored.original).unwrap(),
        storage::hash_file(&original).unwrap()
    );
    assert_eq!(stored.frames[0].zoom, 4.0);
}
#[test]
fn crop_bounds_and_extreme_aspect_ratios_never_escape_source() {
    for dims in [(1, 1), (1, 200), (300, 1), (692, 1024)] {
        for slot in Slot::ALL {
            for frame in [
                CropFrame {
                    x: -5.0,
                    y: 9.0,
                    zoom: f32::NAN,
                },
                CropFrame {
                    x: 1.0,
                    y: 1.0,
                    zoom: 10.0,
                },
            ] {
                let (x, y, w, h) = imaging::crop_rect(dims, slot, frame);
                assert!(w > 0 && h > 0 && x + w <= dims.0 && y + h <= dims.1);
            }
        }
    }
    let img = DynamicImage::new_rgb8(1, 1);
    assert_eq!(
        imaging::render_crop(&img, Slot::Small, CropFrame::default()).width(),
        185
    );
}
#[test]
fn settings_unknown_version_is_not_silently_overwritten() {
    let t = tempfile::tempdir().unwrap();
    let state = AppState {
        version: 999,
        ..Default::default()
    };
    storage::write_json(&t.path().join("state.json"), &state).unwrap();
    assert!(storage::load_state(t.path()).is_err());
    assert_eq!(
        storage::read_json::<AppState>(&t.path().join("state.json"))
            .unwrap()
            .version,
        999
    );
}
#[test]
fn corrupt_backup_blocks_restore() {
    let lab = Lab::new();
    trio(&lab.dest(), 90);
    let r = deploy::execute(&lab.app, &deploy::plan(&lab.root, &[lab.req()]).unwrap()).unwrap();
    fs::write(r.files[0].backup.as_ref().unwrap(), "corrupted").unwrap();
    assert!(deploy::undo_latest(&lab.app).is_err());
    assert_eq!(
        storage::hash_file(&lab.dest().join("Medium.png")).unwrap(),
        storage::hash_file(&lab.source.join("pack/Medium.png")).unwrap()
    );
}
