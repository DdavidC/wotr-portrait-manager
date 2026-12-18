use image::RgbImage;
use std::fs;
use wotr_portrait_manager::{
    game::{self, Quality},
    model::{Slot, TargetKind},
    source_ops,
};

#[test]
fn browse_direct_children_with_independent_filters() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("game");
    let gallery = root.join("Portraits");
    let npc = root.join("Portraits - Npc");
    let pack = gallery.join("A");
    let role = gallery.join("CustomNpcPortraits - B");
    let empty = gallery.join("Empty");
    for folder in [
        &pack,
        &role,
        &empty,
        &npc.join("Bob"),
        &npc.join("Bad"),
        &npc.join("Size"),
    ] {
        fs::create_dir_all(folder).unwrap();
    }
    for s in Slot::ALL {
        let (w, h) = s.size();
        RgbImage::new(w, h).save(pack.join(s.name())).unwrap();
    }
    for dir in [&role, &npc.join("Bob")] {
        fs::copy(pack.join("Medium.png"), dir.join("Medium.png")).unwrap();
    }
    fs::write(role.join("other.current"), b"").unwrap();
    fs::create_dir(role.join("other")).unwrap();
    fs::write(role.join("other/Medium.png"), b"bad").unwrap();
    fs::write(npc.join("Bad/Small.png"), b"bad").unwrap();
    RgbImage::new(8, 8)
        .save(npc.join("Size/Medium.png"))
        .unwrap();
    let before = source_ops::snapshot(&root).unwrap();
    let g = game::scan(&root, &d.path().join("cache"));
    assert_eq!(g.entries.len(), 6);
    assert!(g.warnings.is_empty());
    let entry = |name: &str| g.entries.iter().find(|e| e.asset.label == name).unwrap();
    assert_eq!(entry("A").quality, Quality::Complete);
    assert_eq!(entry("B").quality, Quality::Partial);
    assert!(entry("B").variant);
    assert_eq!(entry("Empty").quality, Quality::Empty);
    assert!(!entry("Empty").viewable());
    assert_eq!(entry("Size").quality, Quality::Error);
    assert_eq!(entry("Bad").quality, Quality::Error);
    assert!(!entry("Bad").viewable());
    let mut found = g
        .entries
        .iter()
        .filter(|e| e.matches(Some(TargetKind::Npc), Some(Quality::Complete), "B"));
    assert_eq!(found.next().unwrap().asset.label, "Bob");
    assert!(found.next().is_none());
    assert_eq!(before, source_ops::snapshot(&root).unwrap());
}
#[test]
fn missing_directories_are_reported_and_never_created() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("gone");
    let g = game::scan(&root, &d.path().join("cache"));
    assert!(g.entries.is_empty());
    assert_eq!(g.warnings.len(), 2);
    assert!(!root.exists());
}
#[cfg(windows)]
#[test]
fn locked_image_has_error_status() {
    use std::os::windows::fs::OpenOptionsExt;
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("Portraits - Npc/X");
    fs::create_dir_all(&path).unwrap();
    let p = path.join("Medium.png");
    RgbImage::new(330, 432).save(&p).unwrap();
    let _held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&p)
        .unwrap();
    let g = game::scan(d.path(), &d.path().join("cache"));
    assert_eq!(g.entries[0].quality, Quality::Error);
    assert!(!g.entries[0].viewable());
}
