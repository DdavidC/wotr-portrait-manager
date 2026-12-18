//! Read only the immediate deployment directories; never traverse variant folders or recipes.
use crate::{model::*, scan, storage};
use anyhow::{Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Quality {
    Complete,
    Partial,
    Empty,
    Error,
}
impl Quality {
    pub const ALL: [Self; 4] = [Self::Complete, Self::Partial, Self::Empty, Self::Error];
    pub fn label(self) -> &'static str {
        match self {
            Self::Complete => "完整",
            Self::Partial => "缺件",
            Self::Empty => "無圖片",
            Self::Error => "異常",
        }
    }
}
#[derive(Clone)]
pub struct Entry {
    pub asset: PortraitAsset,
    pub quality: Quality,
    pub errors: Vec<String>,
    pub variant: bool,
}
impl Entry {
    pub fn viewable(&self) -> bool {
        self.asset.slots.iter().flatten().any(|s| s.error.is_none())
    }
    pub fn matches(&self, kind: Option<TargetKind>, quality: Option<Quality>, query: &str) -> bool {
        kind.is_none_or(|k| k == self.asset.suggested.kind)
            && quality.is_none_or(|q| q == self.quality)
            && self
                .asset
                .label
                .to_lowercase()
                .contains(&query.to_lowercase())
    }
}
#[derive(Default)]
pub struct Gallery {
    pub entries: Vec<Entry>,
    pub warnings: Vec<String>,
}
pub fn scan(root: &Path, cache: &Path) -> Gallery {
    let mut out = Gallery::default();
    for (folder, npc) in [("Portraits", false), ("Portraits - Npc", true)] {
        let dir = root.join(folder);
        let result = storage::ensure_safe_path(&dir).and_then(|_| Ok(fs::read_dir(&dir)?));
        let children = match result {
            Ok(read) => read,
            Err(e) => {
                out.warnings
                    .push(format!("無法列舉 {}：{e}", dir.display()));
                continue;
            }
        };
        for entry in children {
            let child = match entry {
                Ok(child) => child,
                Err(e) => {
                    out.warnings.push(format!("{}：{e}", dir.display()));
                    continue;
                }
            };
            let path = child.path();
            if let Err(e) = storage::ensure_safe_path(&path) {
                out.warnings.push(format!("{}：{e}", path.display()));
                continue;
            }
            if !path.is_dir() {
                continue;
            }
            let mut item = read_folder(path, npc);
            if let Some(image) = [Slot::Medium, Slot::Full, Slot::Small]
                .iter()
                .filter_map(|s| item.asset.slots[s.index()].as_ref())
                .find(|i| i.error.is_none())
            {
                match scan::thumbnail(&image.path, cache) {
                    Ok(p) => item.asset.thumbnail = Some(p),
                    Err(e) => out
                        .warnings
                        .push(format!("{} 縮圖載入失敗：{e}", item.asset.label)),
                }
            }
            out.entries.push(item);
        }
    }
    out.entries
        .sort_by_cached_key(|e| e.asset.label.to_lowercase());
    out
}
fn read_folder(path: PathBuf, npc: bool) -> Entry {
    let folder = path.file_name().unwrap_or_default().to_string_lossy();
    let (kind, name) = if npc {
        (TargetKind::Npc, folder.to_string())
    } else if folder
        .get(..ROLE_PREFIX.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(ROLE_PREFIX))
    {
        (
            TargetKind::Character,
            folder[ROLE_PREFIX.len()..].to_string(),
        )
    } else {
        (TargetKind::General, folder.to_string())
    };
    let mut entry = Entry {
        asset: PortraitAsset {
            id: storage::path_key(&path),
            source_id: String::new(),
            path,
            label: name.clone(),
            slots: [None, None, None],
            original: None,
            thumbnail: None,
            online: true,
            suggested: TargetSpec { kind, name },
        },
        quality: Quality::Empty,
        errors: vec![],
        variant: false,
    };
    if let Err(e) = inspect_slots(&mut entry) {
        entry.errors.push(format!("無法讀取：{e:#}"));
        entry.asset.online = false;
    }
    let slots = &entry.asset.slots;
    entry.quality = if !entry.errors.is_empty() {
        Quality::Error
    } else if slots.iter().all(Option::is_none) {
        Quality::Empty
    } else if Slot::ALL
        .iter()
        .any(|s| (!npc || *s == Slot::Medium) && slots[s.index()].is_none())
    {
        Quality::Partial
    } else {
        Quality::Complete
    };
    entry
}
fn inspect_slots(entry: &mut Entry) -> Result<()> {
    for child in fs::read_dir(&entry.asset.path)? {
        let path = child?.path();
        if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("current"))
            && !path
                .file_stem()
                .is_some_and(|s| s.eq_ignore_ascii_case("root"))
        {
            entry.variant = true;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let Some(slot) = Slot::ALL
            .into_iter()
            .find(|s| s.name().eq_ignore_ascii_case(&name))
        else {
            continue;
        };
        if let Err(e) = storage::ensure_safe_path(&path) {
            entry.errors.push(e.to_string());
            continue;
        }
        ensure!(
            entry.asset.slots[slot.index()].is_none(),
            "規格圖重複：{name}"
        );
        if !path.is_file() {
            entry.errors.push(format!("{name} 並非一般檔案"));
            continue;
        }
        let info = scan::inspect(&path);
        if let Some(e) = &info.error {
            entry.errors.push(format!("{name}：{e}"))
        } else if !info.png || (info.width, info.height) != slot.size() {
            let (w, h) = slot.size();
            entry.errors.push(format!("{name} 應為 {w} × {h} 的 PNG"));
        }
        entry.asset.slots[slot.index()] = Some(info);
    }
    Ok(())
}
