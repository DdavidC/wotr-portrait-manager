use std::fs;
use tempfile::tempdir;
use wotr_portrait_manager::{explorer::Location, model::*};

#[test]
fn shortcuts_and_role_fallback_never_create_or_leave_game_roots() {
    let tmp = tempdir().unwrap();
    let state = AppState {
        game_data: tmp.path().join("資料"),
        game_install: tmp.path().join("遊戲"),
        ..Default::default()
    };
    let shortcuts = Location::shortcuts(&state);
    for (_, location) in &shortcuts {
        assert!(location.resolve().is_err());
    }
    fs::create_dir(&state.game_data).unwrap();
    fs::create_dir(&state.game_install).unwrap();
    for (index, (_, location)) in shortcuts.iter().enumerate() {
        let root = if index < 3 {
            &state.game_data
        } else {
            &state.game_install
        };
        assert_eq!(location.resolve().unwrap(), root);
        if index != 0 && index != 3 {
            assert!(!location.path().exists());
            fs::create_dir(location.path()).unwrap();
        }
        assert_eq!(location.resolve().unwrap(), location.path());
    }
    for (kind, sub) in [
        (TargetKind::General, "Portraits/晨曦"),
        (TargetKind::Character, "Portraits/CustomNpcPortraits - 晨曦"),
        (TargetKind::Npc, "Portraits - Npc/晨曦"),
    ] {
        let loc = Location::target(
            &state.game_data,
            &TargetSpec {
                kind,
                name: "晨曦".into(),
            },
        )
        .unwrap();
        let expected = state.game_data.join(sub);
        assert_eq!(loc.resolve().unwrap(), expected.parent().unwrap());
        assert!(!expected.exists());
        fs::create_dir(&expected).unwrap();
        assert_eq!(loc.resolve().unwrap(), expected);
    }
    let invalid = TargetSpec {
        name: "../逃逸".into(),
        ..Default::default()
    };
    assert!(Location::target(&state.game_data, &invalid).is_err());
    assert!(
        Location::Game {
            root: state.game_data,
            path: state.game_install
        }
        .resolve()
        .is_err()
    );
}

#[test]
fn missing_and_wrong_type_are_not_redirected() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path().to_owned();
    let file = dir.join("原圖 & #1.png");
    assert!(Location::File(file.clone()).resolve().is_err());
    assert!(Location::Folder(file.clone()).resolve().is_err());
    fs::write(&file, b"fixture").unwrap();
    assert_eq!(Location::File(file.clone()).resolve().unwrap(), file);
    assert!(Location::Folder(file.clone()).resolve().is_err());
    assert!(
        Location::Game {
            root: dir.clone(),
            path: file
        }
        .resolve()
        .is_err()
    );
    assert!(Location::File(dir.clone()).resolve().is_err());
    assert_eq!(Location::Folder(dir.clone()).resolve().unwrap(), dir);
}

#[cfg(windows)]
#[test]
#[ignore = "opens Windows Explorer on isolated test data"]
fn explorer_smoke() {
    let root = std::env::current_dir()
        .unwrap()
        .join("target/smoke/explorer");
    fs::create_dir_all(&root).unwrap();
    let file = root.join("定位測試 & 100%.png");
    image::RgbImage::new(12, 12).save(&file).unwrap();
    Location::Folder(root).open().unwrap();
    Location::File(file.canonicalize().unwrap()).open().unwrap();
}
