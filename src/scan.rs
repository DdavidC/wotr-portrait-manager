use crate::{imaging, model::*, storage};
use anyhow::{Result, bail};
use image::{GenericImageView, ImageFormat};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub struct ScanResult {
    pub assets: Vec<PortraitAsset>,
    pub warnings: Vec<String>,
}
pub fn suggest(path: &Path) -> TargetSpec {
    let parts: Vec<_> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    for p in parts.iter().rev() {
        if p.to_lowercase().starts_with(&ROLE_PREFIX.to_lowercase()) {
            return TargetSpec {
                kind: TargetKind::Character,
                name: p[ROLE_PREFIX.len()..].to_string(),
            };
        }
    }
    for pair in parts.windows(2) {
        if pair[0].eq_ignore_ascii_case("Portraits - Npc") {
            return TargetSpec {
                kind: TargetKind::Npc,
                name: pair[1].clone(),
            };
        }
    }
    TargetSpec {
        kind: TargetKind::General,
        name: path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string(),
    }
}
pub(crate) fn inspect(path: &Path) -> ImageInfo {
    match imaging::decode(path) {
        Ok((i, png)) => ImageInfo {
            path: path.to_path_buf(),
            width: i.width(),
            height: i.height(),
            png,
            error: None,
        },
        Err(e) => ImageInfo {
            path: path.to_path_buf(),
            width: 0,
            height: 0,
            png: false,
            error: Some(format!("無法解碼：{e}")),
        },
    }
}
pub(crate) fn thumbnail(path: &Path, cache: &Path) -> Result<PathBuf> {
    let digest = storage::hash_file(path)?;
    let out = cache.join(format!("{digest}.png"));
    if !out.is_file() {
        fs::create_dir_all(cache)?;
        let (i, _) = imaging::decode(path)?;
        let mut buffer = std::io::Cursor::new(Vec::new());
        i.thumbnail(200, 240)
            .write_to(&mut buffer, ImageFormat::Png)?;
        storage::atomic_write(&out, &buffer.into_inner())?;
    }
    Ok(out)
}
pub fn scan(
    sources: &[SourceRoot],
    old: &[PortraitAsset],
    cache: &Path,
    cancel: &AtomicBool,
    progress: impl Fn(&str),
) -> Result<ScanResult> {
    let mut out = ScanResult {
        assets: vec![],
        warnings: vec![],
    };
    let mut visited = HashSet::new();
    let mut ids = HashSet::new();
    // Never index our generated thumbnails, even if a source is an ancestor of the cache.
    fs::create_dir_all(cache)?;
    let cache_root = fs::canonicalize(cache)?;
    for source in sources {
        if !source.path.is_dir() {
            out.warnings
                .push(format!("來源離線：{}", source.path.display()));
            for a in old.iter().filter(|a| a.source_id == source.id) {
                let mut a = a.clone();
                a.online = false;
                if ids.insert(a.id.clone()) {
                    out.assets.push(a);
                }
            }
            continue;
        }
        if let Err(e) = storage::ensure_safe_path(&source.path) {
            out.warnings.push(e.to_string());
            continue;
        }
        let mut stack = vec![source.path.clone()];
        while let Some(dir) = stack.pop() {
            if cancel.load(Ordering::Relaxed) {
                bail!("掃描已取消，原索引保留");
            }
            let canonical = match fs::canonicalize(&dir) {
                Ok(p) => p,
                Err(e) => {
                    out.warnings.push(format!("{}: {e}", dir.display()));
                    continue;
                }
            };
            let internal = canonical.components().any(|c| {
                c.as_os_str()
                    .to_string_lossy()
                    .starts_with(crate::source_ops::TEMP_PREFIX)
            }) || cache_root.parent().is_some_and(|app| {
                ["history", "source-history"]
                    .iter()
                    .any(|name| canonical.starts_with(app.join(name)))
            });
            if internal
                || canonical.starts_with(&cache_root)
                || !visited.insert(storage::path_key(&canonical))
            {
                continue;
            }
            progress(&dir.to_string_lossy());
            let entries = match fs::read_dir(&dir) {
                Ok(e) => e,
                Err(e) => {
                    out.warnings.push(format!("{}: {e}", dir.display()));
                    continue;
                }
            };
            let mut files = Vec::new();
            for entry in entries {
                let entry = match entry {
                    Ok(e) => e,
                    Err(e) => {
                        out.warnings.push(e.to_string());
                        continue;
                    }
                };
                let path = entry.path();
                if entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(crate::source_ops::TEMP_PREFIX)
                {
                    continue;
                }
                if storage::is_link(&path).unwrap_or(true) {
                    continue;
                }
                if path.is_dir() {
                    stack.push(path);
                } else if path.is_file() {
                    files.push(path);
                }
            }
            files.sort();
            let mut slots: [Option<ImageInfo>; 3] = [None, None, None];
            for slot in Slot::ALL {
                if let Some(path) = files.iter().find(|p| {
                    p.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .eq_ignore_ascii_case(slot.name())
                }) {
                    slots[slot.index()] = Some(inspect(path));
                }
            }
            if slots.iter().any(Option::is_some) {
                let preview = [Slot::Medium, Slot::Full, Slot::Small]
                    .into_iter()
                    .filter_map(|s| slots[s.index()].as_ref())
                    .find(|i| i.error.is_none())
                    .map(|i| i.path.clone());
                let thumb = preview.and_then(|p| thumbnail(&p, cache).ok());
                let id = storage::hash_bytes(storage::path_key(&canonical).as_bytes());
                if ids.insert(id.clone()) {
                    out.assets.push(PortraitAsset {
                        id,
                        source_id: source.id.clone(),
                        label: label(&dir, &source.path),
                        path: dir.clone(),
                        slots,
                        original: None,
                        thumbnail: thumb,
                        online: true,
                        suggested: suggest(&dir),
                    });
                }
            }
            for file in files {
                if Slot::ALL.iter().any(|s| {
                    file.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .eq_ignore_ascii_case(s.name())
                }) {
                    continue;
                }
                let ext = file
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
                    continue;
                }
                if cancel.load(Ordering::Relaxed) {
                    bail!("掃描已取消，原索引保留");
                }
                let info = inspect(&file);
                let thumb = thumbnail(&file, cache).ok();
                let canonical = fs::canonicalize(&file)?;
                let id = storage::hash_bytes(storage::path_key(&canonical).as_bytes());
                if ids.insert(id.clone()) {
                    out.assets.push(PortraitAsset {
                        id,
                        source_id: source.id.clone(),
                        path: file.clone(),
                        label: label(&file, &source.path),
                        slots: [None, None, None],
                        original: Some(info),
                        thumbnail: thumb,
                        online: true,
                        suggested: suggest(&file),
                    });
                }
            }
        }
    }
    out.assets.sort_by(|a, b| a.label.cmp(&b.label));
    Ok(out)
}
fn label(path: &Path, root: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    if rel.as_os_str().is_empty() {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string()
    } else {
        rel.to_string_lossy().to_string()
    }
}
pub fn existing_targets(base: &Path, kind: TargetKind) -> Vec<String> {
    let folder = base.join(if kind == TargetKind::Npc {
        "Portraits - Npc"
    } else {
        "Portraits"
    });
    let mut names = vec![];
    if let Ok(entries) = fs::read_dir(folder) {
        for entry in entries.flatten() {
            if !entry.path().is_dir() || storage::is_link(&entry.path()).unwrap_or(true) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let role = name.to_lowercase().starts_with(&ROLE_PREFIX.to_lowercase());
            match kind {
                TargetKind::Character if role => names.push(name[ROLE_PREFIX.len()..].to_string()),
                TargetKind::General if !role => names.push(name),
                TargetKind::Npc => names.push(name),
                _ => {}
            }
        }
    }
    names.sort();
    names
}
pub type PreviewPixels = ([usize; 2], Vec<u8>, (u32, u32));

pub fn preview_rgba(path: &Path, max: u32) -> Result<PreviewPixels> {
    let (image, _) = imaging::decode(path)?;
    let dims = image.dimensions();
    let small = image.thumbnail(max, max).to_rgba8();
    Ok((
        [small.width() as usize, small.height() as usize],
        small.into_raw(),
        dims,
    ))
}
