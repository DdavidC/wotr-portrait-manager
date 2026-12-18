//! Source organization is deliberately separate from game deployment.
use crate::{model::*, storage};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

pub const TEMP_PREFIX: &str = ".wpm-source-";

mod journal;
pub(crate) mod platform;
pub use journal::*;

pub fn key(path: &Path) -> String {
    storage::path_key(&display_path(path))
        .trim_end_matches('\\')
        .to_string()
}
fn display_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(unc) = text.strip_prefix("\\\\?\\UNC\\") {
        PathBuf::from(format!("\\\\{unc}"))
    } else {
        PathBuf::from(text.strip_prefix("\\\\?\\").unwrap_or(&text))
    }
}
pub fn within(path: &Path, root: &Path) -> bool {
    let p = key(path);
    let r = key(root);
    p == r || p.starts_with(&format!("{}\\", r.trim_end_matches('\\')))
}
pub fn relocated(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    if !within(path, from) {
        return None;
    }
    // Canonical Windows paths may contain a verbatim prefix; compare normalized
    // keys, but retain the original casing of all relative components.
    let p = display_path(path);
    let count = display_path(from).components().count();
    let relative = p.components().skip(count).collect::<PathBuf>();
    Some(entry_path(to, &relative))
}
fn entry_path(root: &Path, relative: &Path) -> PathBuf {
    if relative.as_os_str().is_empty() {
        root.to_path_buf()
    } else {
        root.join(relative)
    }
}
fn canonical(path: &Path) -> Result<PathBuf> {
    storage::ensure_safe_path(path)?;
    fs::canonicalize(path).with_context(|| format!("無法存取 {}", path.display()))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    pub relative: PathBuf,
    pub directory: bool,
    pub bytes: u64,
    pub hash: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Snapshot(pub Vec<Entry>);
impl Snapshot {
    pub fn files(&self) -> usize {
        self.0.iter().filter(|e| !e.directory).count()
    }
    pub fn bytes(&self) -> u64 {
        self.0.iter().map(|e| e.bytes).sum()
    }
}
pub fn snapshot(root: &Path) -> Result<Snapshot> {
    storage::ensure_safe_path(root)?;
    let mut stack = vec![root.to_path_buf()];
    let mut entries = Vec::new();
    while let Some(path) = stack.pop() {
        ensure!(
            !storage::is_link(&path)?,
            "不支援連結或接合點：{}",
            path.display()
        );
        let m = fs::symlink_metadata(&path)?;
        ensure!(
            m.is_dir() || m.is_file(),
            "不支援的檔案類型：{}",
            path.display()
        );
        if m.is_dir() {
            for e in fs::read_dir(&path)? {
                stack.push(e?.path());
            }
        }
        entries.push(Entry {
            relative: path.strip_prefix(root)?.into(),
            directory: m.is_dir(),
            bytes: if m.is_file() { m.len() } else { 0 },
            hash: if m.is_file() {
                storage::hash_file(&path)?
            } else {
                String::new()
            },
        });
    }
    entries.sort_by_key(|e| key(&e.relative));
    Ok(Snapshot(entries))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scope {
    pub app: PathBuf,
    pub roots: Vec<SourceRoot>,
}
impl Scope {
    pub fn new(app: &Path, roots: &[SourceRoot]) -> Self {
        Self {
            app: app.into(),
            roots: roots.to_vec(),
        }
    }
    pub fn internal(&self, p: &Path) -> bool {
        p.components()
            .any(|c| c.as_os_str().to_string_lossy().starts_with(TEMP_PREFIX))
            || (within(p, &self.app) && !within(p, &self.app.join("library")))
    }
    pub fn destination(&self, p: &Path) -> Result<PathBuf> {
        let p = canonical(p)?;
        ensure!(p.is_dir(), "目的位置必須是目錄");
        ensure!(!self.internal(&p), "不可操作程式內部資料區");
        ensure!(
            self.roots.iter().any(|r| within(&p, &r.path)),
            "目的位置不在已加入的來源內"
        );
        Ok(p)
    }
    pub fn asset(&self, asset: &PortraitAsset) -> Result<PathBuf> {
        ensure!(asset.online, "來源離線：{}", asset.label);
        let p = canonical(&asset.path)?;
        ensure!(
            self.roots.iter().any(|r| within(&p, &r.path)),
            "資源不在已加入的來源內"
        );
        ensure!(
            !self.internal(&p) && !within(&self.app, &p),
            "不可操作程式內部資料區"
        );
        ensure!(
            !self.roots.iter().any(|r| within(&r.path, &p)),
            "不可操作來源根目錄或包含其他來源入口的資料夾"
        );
        ensure!(
            p.is_file() == asset.is_original(),
            "資源類型已改變，請重新掃描"
        );
        Ok(p)
    }
    pub fn directories(&self, parent: &Path) -> Result<Vec<PathBuf>> {
        let parent = self.destination(parent)?;
        let mut result = Vec::new();
        for entry in fs::read_dir(parent)? {
            let path = entry?.path();
            if !self.internal(&path) && !storage::is_link(&path)? && path.is_dir() {
                result.push(path);
            }
        }
        result.sort_by_key(|p| key(p));
        Ok(result)
    }
    pub fn create_directory(&self, parent: &Path, name: &str) -> Result<PathBuf> {
        storage::validate_name(name)?;
        ensure!(!name.starts_with(TEMP_PREFIX), "此名稱為程式保留");
        let p = self.destination(parent)?.join(name);
        ensure!(!occupied(&p)?, "同名項目已存在");
        fs::create_dir(&p)?;
        Ok(p)
    }
}

pub fn occupied(path: &Path) -> Result<bool> {
    let parent = path.parent().context("缺少父目錄")?;
    for entry in fs::read_dir(parent)? {
        if key(&entry?.path()) == key(path) {
            return Ok(true);
        }
    }
    Ok(false)
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Operation {
    Move,
    Recycle,
}
#[derive(Clone, Debug, Default)]
pub enum NameChoice {
    #[default]
    Skip,
    Rename(String),
    Numbered,
}
#[derive(Clone, Debug)]
pub struct Request {
    pub asset: PortraitAsset,
    pub name: NameChoice,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlannedItem {
    pub from: PathBuf,
    pub to: Option<PathBuf>,
    pub contents: Snapshot,
    pub included: Vec<String>,
    pub skip: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plan {
    pub scope: Scope,
    pub operation: Operation,
    pub items: Vec<PlannedItem>,
    pub destination: Option<PathBuf>,
    pub destination_stamp: Vec<String>,
}
fn directory_stamp(dir: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let m = fs::metadata(dir)?;
    out.push(format!(
        "root:{:?}:{:?}",
        m.created().ok(),
        m.permissions().readonly()
    ));
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with(TEMP_PREFIX) {
            continue;
        }
        let m = fs::symlink_metadata(entry.path())?;
        out.push(format!(
            "{}:{}:{}:{:?}",
            key(&entry.path()),
            m.is_dir(),
            m.len(),
            m.modified().ok()
        ));
    }
    out.sort();
    Ok(out)
}
pub fn plan(scope: &Scope, requests: &[Request], destination: Option<&Path>) -> Result<Plan> {
    ensure!(!requests.is_empty(), "請先選取資源");
    let destination = destination.map(|p| scope.destination(p)).transpose()?;
    let operation = if destination.is_some() {
        Operation::Move
    } else {
        Operation::Recycle
    };
    let mut inputs = requests
        .iter()
        .map(|r| Ok((scope.asset(&r.asset)?, r)))
        .collect::<Result<Vec<_>>>()?;
    inputs.sort_by_key(|(p, _)| p.components().count());
    let mut items: Vec<PlannedItem> = Vec::new();
    let mut reserved = HashSet::new();
    for (from, request) in inputs {
        if let Some(parent) = items.iter_mut().find(|i| within(&from, &i.from)) {
            parent.included.push(request.asset.label.clone());
            continue;
        }
        let mut skip = false;
        let to = if let Some(dest) = &destination {
            ensure!(!within(dest, &from), "不可移到自身或子目錄");
            let name = match &request.name {
                NameChoice::Rename(n) => n.clone(),
                _ => from
                    .file_name()
                    .context("缺少名稱")?
                    .to_string_lossy()
                    .to_string(),
            };
            storage::validate_name(&name)?;
            ensure!(!name.starts_with(TEMP_PREFIX), "此名稱為程式保留");
            let mut path = dest.join(&name);
            ensure!(key(&path) != key(&from), "來源與目的位置相同");
            if matches!(request.name, NameChoice::Numbered) {
                let original = Path::new(&name);
                let stem = if from.is_file() {
                    original.file_stem().unwrap().to_string_lossy().to_string()
                } else {
                    name.clone()
                };
                let suffix = if from.is_file() {
                    original
                        .extension()
                        .map(|e| format!(".{}", e.to_string_lossy()))
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                let mut number = 2;
                while occupied(&path)? || reserved.contains(&key(&path)) {
                    path = dest.join(format!("{stem} ({number}){suffix}"));
                    number += 1;
                }
            } else if occupied(&path)? || reserved.contains(&key(&path)) {
                if matches!(request.name, NameChoice::Rename(_)) {
                    bail!("重新命名後仍有衝突：{}", path.display());
                }
                skip = true;
            }
            reserved.insert(key(&path));
            Some(path)
        } else {
            None
        };
        items.push(PlannedItem {
            contents: snapshot(&from)?,
            from,
            to,
            included: vec![request.asset.label.clone()],
            skip,
        });
    }
    let destination_stamp = destination
        .as_ref()
        .map(|p| directory_stamp(p))
        .transpose()?
        .unwrap_or_default();
    Ok(Plan {
        scope: scope.clone(),
        operation,
        items,
        destination,
        destination_stamp,
    })
}
pub fn validate(plan: &Plan) -> Result<()> {
    if let Some(p) = &plan.destination {
        plan.scope.destination(p)?;
        ensure!(
            directory_stamp(p)? == plan.destination_stamp,
            "目的目錄已變更，請重新預覽"
        );
    }
    for item in plan.items.iter().filter(|i| !i.skip) {
        ensure!(
            snapshot(&item.from)? == item.contents,
            "來源內容已變更，請重新預覽：{}",
            item.from.display()
        );
        if let Some(to) = &item.to {
            ensure!(!occupied(to)?, "目的位置已存在，請重新預覽");
        }
    }
    Ok(())
}
