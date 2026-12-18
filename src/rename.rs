//! One item, one parent. Only unfinished synchronization and restore dependencies
//! are persisted; a rename is never a move/deploy undo candidate.
use crate::{
    deploy,
    model::*,
    source_ops::{self, Scope, Snapshot, key, within},
    storage,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Item {
    Source(PathBuf),
    Game(TargetSpec),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub item: Item,
    pub from: PathBuf,
    pub to: PathBuf,
    pub name: String,
    pub contents: Snapshot,
    pub mappings: Vec<String>,
    pub queued: Vec<usize>,
    pub batches: Vec<String>,
    identity: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Journal {
    pending: Option<Plan>,
    protected: Vec<Protection>,
}

#[derive(Serialize, Deserialize)]
struct Protection {
    batch: String,
    original: PathBuf,
    identity: String,
}

#[cfg(windows)]
fn identity(path: &Path) -> Result<String> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows::Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle,
        },
    };
    let file = fs::OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The file owns the handle for the entire call.
    unsafe {
        GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info)?;
    }
    Ok(format!(
        "{}:{}:{}:{}:{}",
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
        info.ftCreationTime.dwHighDateTime,
        info.ftCreationTime.dwLowDateTime
    ))
}
#[cfg(unix)]
fn identity(path: &Path) -> Result<String> {
    use std::os::unix::fs::MetadataExt;
    let m = fs::metadata(path)?;
    Ok(format!("{}:{}", m.dev(), m.ino()))
}

fn load(app: &Path) -> Result<Journal> {
    let file = app.join("rename-state.json");
    storage::ensure_safe_path(&file)?;
    if file.try_exists()? {
        storage::read_json(&file)
    } else {
        Ok(Journal::default())
    }
}
fn save(app: &Path, journal: &Journal) -> Result<()> {
    storage::write_json(&app.join("rename-state.json"), journal)
}
pub fn ensure_ready(app: &Path) -> Result<()> {
    ensure!(load(app)?.pending.is_none(), "有未完成的更名，請先重試同步");
    Ok(())
}

// Check actual spelling as Windows resolves both names for case-only renames.
fn present(path: &Path) -> Result<bool> {
    storage::ensure_safe_path(path)?;
    let Some(parent) = path.parent() else {
        return Ok(false);
    };
    if !parent.try_exists()? {
        return Ok(false);
    }
    for e in fs::read_dir(parent)? {
        if Some(e?.file_name().as_os_str()) == path.file_name() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Returns whether this batch needs stricter post-rename content checks.
pub(crate) fn check_restore(app: &Path, batch: &str) -> Result<bool> {
    let journal = load(app)?;
    ensure!(journal.pending.is_none(), "請先完成更名同步");
    let mut protected = false;
    for g in journal.protected.iter().filter(|g| g.batch == batch) {
        protected = true;
        ensure!(
            present(&g.original)? && identity(&g.original)? == g.identity,
            "本批位置曾更名，請先將原項目改回原名再還原：{}",
            g.original.display()
        );
    }
    Ok(protected)
}

fn overlaps(a: &Path, b: &Path) -> bool {
    within(a, b) || within(b, a)
}
fn boundary(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.into())
}

impl Item {
    pub fn current_name(&self) -> String {
        match self {
            Self::Game(t) => t.name.clone(),
            Self::Source(p) => if p.is_file() {
                p.file_stem()
            } else {
                p.file_name()
            }
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        }
    }

    pub fn path(&self, state: &AppState) -> Result<PathBuf> {
        match self {
            Self::Source(p) => Ok(p.clone()),
            Self::Game(t) => deploy::target_path(&state.game_data, t),
        }
    }

    fn affects(&self, path: &Path, target: &TargetSpec) -> bool {
        match self {
            Self::Source(root) => within(path, root),
            Self::Game(old) => {
                old.kind == target.kind && old.name.to_lowercase() == target.name.to_lowercase()
            }
        }
    }

    pub fn check(&self, app: &Path, state: &AppState) -> Result<PathBuf> {
        let raw = self.path(state)?;
        storage::ensure_safe_path(&raw)?;
        let p = fs::canonicalize(&raw)
            .with_context(|| format!("無法存取，請重新掃描：{}", raw.display()))?;
        ensure!(key(&raw) == key(&p), "路徑已變更，請重新掃描");
        let scope = Scope::new(app, &state.sources);
        ensure!(
            !scope.internal(&p) && !within(app, &p) && key(&p) != key(&app.join("library")),
            "不可更名程式資料或我的製作根目錄"
        );
        match self {
            Self::Source(_) => {
                let parent = p.parent().context("不可更名根目錄")?;
                scope.destination(parent)?;
                ensure!(
                    !state.sources.iter().any(|s| within(&boundary(&s.path), &p)),
                    "不可更名來源根目錄或包含其他來源入口的資料夾"
                );
                if p.is_file() {
                    ensure!(
                        state
                            .assets
                            .iter()
                            .any(|a| a.is_original() && a.online && key(&a.path) == key(&p)),
                        "請選擇圖庫中的單張原圖"
                    );
                }
                ensure!(p.is_dir() || p.is_file(), "項目無法辨識");
            }
            Self::Game(_) => {
                ensure!(p.is_dir() && !overlaps(&p, app), "只能更名遊戲肖像資料夾");
            }
        }
        self.check_overlap(state, &p)?;
        Ok(p)
    }

    fn check_overlap(&self, state: &AppState, p: &Path) -> Result<()> {
        let overlap = match self {
            Self::Source(_) => ["Portraits", "Portraits - Npc"]
                .iter()
                .any(|s| overlaps(p, &boundary(&state.game_data.join(s)))),
            Self::Game(_) => state
                .sources
                .iter()
                .any(|s| overlaps(p, &boundary(&s.path))),
        };
        ensure!(!overlap, "遊戲肖像與來源目錄重疊，只能瀏覽");
        Ok(())
    }

    pub fn destination(&self, app: &Path, state: &AppState, name: &str) -> Result<PathBuf> {
        storage::validate_name(name)?;
        ensure!(
            !name.to_lowercase().starts_with(source_ops::TEMP_PREFIX),
            "程式保留名稱"
        );
        let from = self.check(app, state)?;
        let to = match self {
            Self::Source(_) if from.is_file() => {
                let ext = from
                    .extension()
                    .context("原圖缺少副檔名")?
                    .to_string_lossy();
                let filename = format!("{name}.{ext}");
                ensure!(
                    !Slot::ALL
                        .iter()
                        .any(|s| s.name().eq_ignore_ascii_case(&filename)),
                    "單圖不能使用肖像規格檔名"
                );
                from.with_file_name(filename)
            }
            Self::Source(_) => from.with_file_name(name),
            Self::Game(t) => {
                let target = deploy::target_path(
                    &state.game_data,
                    &TargetSpec {
                        kind: t.kind,
                        name: name.into(),
                    },
                )?;
                from.with_file_name(target.file_name().context("無效目標")?)
            }
        };
        ensure!(to != from, "請輸入新名稱");
        for e in fs::read_dir(from.parent().context("缺少父目錄")?)? {
            let entry = e?;
            ensure!(
                key(&entry.path()) != key(&to)
                    || Some(entry.file_name().as_os_str()) == from.file_name(),
                "名稱已存在，請重新輸入"
            );
        }
        if to.try_exists()? {
            ensure!(
                key(&to) == key(&from) && identity(&from)? == identity(&to)?,
                "名稱已存在，請重新輸入"
            );
        }
        self.check_overlap(state, &to)?;
        if matches!(self, Self::Source(_)) {
            ensure!(
                !state.sources.iter().any(|s| within(&s.path, &to))
                    && !within(app, &to)
                    && key(&to) != key(&app.join("library")),
                "新名稱與受保護目錄衝突"
            );
            ensure!(
                !state
                    .assets
                    .iter()
                    .any(|a| within(&a.path, &to) && !within(&a.path, &from)),
                "新位置仍有舊索引，請重新掃描"
            );
        }
        Ok(to)
    }
}

pub fn preview(
    app: &Path,
    state: &AppState,
    queue: &[DeploymentRequest],
    item: Item,
    name: &str,
) -> Result<Plan> {
    ensure_ready(app)?;
    let from = item.check(app, state)?;
    let to = item.destination(app, state, name)?;
    let mut batches = vec![];
    for r in source_ops::records(app)? {
        ensure!(!r.pending() && r.synced, "請先完成來源操作");
        if r.can_undo()
            && r.changes().iter().any(|(origin, dest)| {
                within(origin, &from) || dest.as_ref().is_some_and(|p| overlaps(p, &from))
            })
        {
            batches.push(r.id);
        }
    }
    for r in deploy::records(app)? {
        ensure!(!deploy::needs_recovery(&r.status), "請先恢復部署");
        if r.status == deploy::Status::Committed
            && r.files.iter().any(|f| within(&f.planned.dest, &from))
        {
            batches.push(r.id);
        }
    }
    let mappings = state
        .mappings
        .iter()
        .filter(|m| match &item {
            Item::Source(_) => state
                .assets
                .iter()
                .any(|a| a.id == m.asset_id && within(&a.path, &from)),
            Item::Game(_) => item.affects(&from, &m.target),
        })
        .map(|m| m.asset_id.clone())
        .collect();
    let queued = queue
        .iter()
        .enumerate()
        .filter_map(|(i, r)| item.affects(&r.asset.path, &r.target).then_some(i))
        .collect();
    Ok(Plan {
        item,
        contents: source_ops::snapshot(&from)?,
        identity: identity(&from)?,
        from,
        to,
        name: name.into(),
        mappings,
        queued,
        batches,
    })
}

impl Plan {
    pub fn changes(&self) -> [(PathBuf, Option<PathBuf>); 1] {
        [(self.from.clone(), Some(self.to.clone()))]
    }
    pub fn sync_queue(&self, state: &AppState, queue: &mut Vec<DeploymentRequest>) {
        match &self.item {
            Item::Source(_) => source_ops::update_queue(queue, &self.changes(), state),
            Item::Game(_) => {
                for r in queue {
                    if self.item.affects(&r.asset.path, &r.target) {
                        r.target.name.clone_from(&self.name);
                    }
                }
            }
        }
    }
    fn synchronize(&self, state: &mut AppState) {
        match &self.item {
            Item::Source(_) => {
                source_ops::apply_changes(state, &self.changes());
            }
            Item::Game(_) => {
                for m in &mut state.mappings {
                    if self.mappings.contains(&m.asset_id)
                        && self.item.affects(&self.from, &m.target)
                    {
                        m.target.name.clone_from(&self.name);
                    }
                }
            }
        }
    }
}

// This is also the startup path. Never replay the filesystem rename on retry.
pub fn recover(app: &Path, state: &mut AppState) -> Result<Option<Plan>> {
    let mut j = load(app)?;
    let Some(plan) = j.pending.take() else {
        return Ok(None);
    };
    ensure!(
        key(&plan.item.path(state)?) == key(&plan.from) && plan.from.parent() == plan.to.parent(),
        "更名紀錄與目前位置不符，請核對 {}",
        plan.from.display()
    );
    let old = present(&plan.from)?;
    let new = present(&plan.to)?;
    ensure!(
        old != new,
        "無法判斷更名結果，已保留現況。請核對 {} 與 {}",
        plan.from.display(),
        plan.to.display()
    );
    let actual = if old { &plan.from } else { &plan.to };
    ensure!(
        identity(actual)? == plan.identity && source_ops::snapshot(actual)? == plan.contents,
        "更名項目已變動，請核對 {}",
        actual.display()
    );
    if old {
        save(app, &j)?;
        return Ok(None);
    }
    for batch in &plan.batches {
        if !j
            .protected
            .iter()
            .any(|g| g.batch == *batch && g.identity == plan.identity)
        {
            j.protected.push(Protection {
                batch: batch.clone(),
                original: plan.from.clone(),
                identity: plan.identity.clone(),
            });
        }
    }
    let mut next = state.clone();
    plan.synchronize(&mut next);
    storage::write_json(&app.join("state.json"), &next)?;
    save(app, &j)?;
    *state = next;
    Ok(Some(plan))
}

pub fn execute(
    app: &Path,
    state: &mut AppState,
    queue: &[DeploymentRequest],
    plan: &Plan,
) -> Result<()> {
    let fresh = preview(app, state, queue, plan.item.clone(), &plan.name)?;
    ensure!(fresh == *plan, "內容或配對已變動，請重新預覽");
    let mut j = load(app)?;
    j.pending = Some(fresh);
    save(app, &j)?;
    if let Err(e) = source_ops::platform::rename(&plan.from, &plan.to) {
        j.pending = None;
        save(app, &j)?;
        return Err(e.context("更名失敗，請檢查權限及是否被占用"));
    }
    recover(app, state)
        .context("已更名，配對待同步")?
        .context("更名未完成，請重新掃描")?;
    Ok(())
}
