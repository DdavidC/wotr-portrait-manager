use super::*;
use std::{
    io::{Read, Write},
    sync::atomic::{AtomicBool, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Phase {
    Pending,
    Renaming,
    Copying,
    Publishing,
    Cleaning,
    Recycling,
    Done,
    Skipped,
}
impl Phase {
    pub fn terminal(self) -> bool {
        matches!(self, Self::Done | Self::Skipped)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "尚未執行",
            Self::Renaming => "正在搬移",
            Self::Copying => "正在複製",
            Self::Publishing => "正在放置",
            Self::Cleaning => "正在清理原位置",
            Self::Recycling => "正在回收",
            Self::Done => "已完成",
            Self::Skipped => "已略過",
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Transfer {
    pub from: PathBuf,
    pub to: Option<PathBuf>,
    pub stage: PathBuf,
    pub contents: Snapshot,
    pub phase: Phase,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ItemRecord {
    pub forward: Transfer,
    pub undo: Option<Transfer>,
    pub message: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Record {
    pub version: u32,
    pub id: String,
    pub timestamp: u64,
    pub operation: Operation,
    pub scope: Scope,
    pub items: Vec<ItemRecord>,
    pub undoing: bool,
    pub synced: bool,
    pub message: String,
}
impl Record {
    pub fn pending(&self) -> bool {
        self.items.iter().any(|i| {
            if self.undoing {
                i.undo.as_ref().is_some_and(|u| !u.phase.terminal())
            } else {
                !i.forward.phase.terminal()
            }
        })
    }
    pub fn can_undo(&self) -> bool {
        self.operation == Operation::Move
            && !self.pending()
            && !self.undoing
            && self.items.iter().any(|i| i.forward.phase == Phase::Done)
    }
    pub fn completed(&self) -> usize {
        self.items
            .iter()
            .filter(|i| {
                if self.undoing {
                    i.undo.as_ref().is_some_and(|u| u.phase == Phase::Done)
                } else {
                    i.forward.phase == Phase::Done
                }
            })
            .count()
    }
    pub fn changes(&self) -> Vec<(PathBuf, Option<PathBuf>)> {
        self.items
            .iter()
            .filter_map(|i| {
                if self.undoing {
                    i.undo
                        .as_ref()
                        .filter(|u| u.phase == Phase::Done)
                        .map(|u| (u.from.clone(), u.to.clone()))
                } else if i.forward.phase == Phase::Done {
                    Some((i.forward.from.clone(), i.forward.to.clone()))
                } else {
                    None
                }
            })
            .collect()
    }
}
fn record_path(app: &Path, id: &str) -> Result<PathBuf> {
    uuid::Uuid::parse_str(id)?;
    let path = app.join("source-history").join(format!("{id}.json"));
    storage::ensure_safe_path(&path)?;
    Ok(path)
}
fn save(app: &Path, record: &Record) -> Result<()> {
    storage::write_json(&record_path(app, &record.id)?, record)
}
pub fn records(app: &Path) -> Result<Vec<Record>> {
    let dir = app.join("source-history");
    storage::ensure_safe_path(&dir)?;
    if !dir.exists() {
        return Ok(vec![]);
    }
    let mut out = vec![];
    for e in fs::read_dir(dir)? {
        let path = e?.path();
        if path.extension().is_some_and(|s| s == "json") {
            storage::ensure_safe_path(&path)?;
            let record: Record = storage::read_json(&path)?;
            ensure!(
                record.version == 1
                    && record_path(app, &record.id)?.file_name() == path.file_name(),
                "來源操作紀錄版本或名稱錯誤"
            );
            ensure!(
                key(&record.scope.app) == key(app),
                "來源操作紀錄不屬於目前資料目錄"
            );
            out.push(record);
        }
    }
    out.sort_by_key(|r| std::cmp::Reverse(r.timestamp));
    Ok(out)
}
pub fn blocked(app: &Path) -> Result<bool> {
    Ok(records(app)?.iter().any(|r| r.pending() || !r.synced))
}

/// Injectable only at the OS boundary: ordinary tests never use the user's bin.
pub trait FileBackend {
    fn recycle(&self, path: &Path) -> Result<()>;
    fn force_copy(&self) -> bool {
        false
    }
}
pub struct NativeBackend;
impl FileBackend for NativeBackend {
    fn recycle(&self, p: &Path) -> Result<()> {
        super::platform::recycle(p)
    }
}

pub fn execute(
    plan: &Plan,
    state: &mut AppState,
    cancel: &AtomicBool,
    progress: impl Fn(&str),
) -> Result<Record> {
    execute_with(plan, state, cancel, progress, &NativeBackend)
}
pub fn execute_with(
    plan: &Plan,
    state: &mut AppState,
    cancel: &AtomicBool,
    progress: impl Fn(&str),
    backend: &dyn FileBackend,
) -> Result<Record> {
    ensure!(!blocked(&plan.scope.app)?, "請先處理未完成的來源操作");
    crate::rename::ensure_ready(&plan.scope.app)?;
    ensure!(
        same_roots(&state.sources, &plan.scope.roots),
        "來源設定已改變，請重新預覽"
    );
    validate(plan)?;
    let id = uuid::Uuid::new_v4().to_string();
    let previous = records(&plan.scope.app)?.first().map_or(0, |r| r.timestamp);
    let mut record = Record {
        version: 1,
        id: id.clone(),
        timestamp: (SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64)
            .max(previous + 1),
        operation: plan.operation,
        scope: plan.scope.clone(),
        items: plan
            .items
            .iter()
            .enumerate()
            .map(|(n, i)| ItemRecord {
                forward: Transfer {
                    from: i.from.clone(),
                    to: i.to.clone(),
                    stage: i
                        .to
                        .as_ref()
                        .and_then(|p| p.parent())
                        .unwrap_or(&plan.scope.app)
                        .join(format!("{TEMP_PREFIX}{id}-{n}")),
                    contents: i.contents.clone(),
                    phase: if i.skip {
                        Phase::Skipped
                    } else {
                        Phase::Pending
                    },
                },
                undo: None,
                message: if i.skip {
                    "同名衝突，略過".into()
                } else {
                    String::new()
                },
            })
            .collect(),
        undoing: false,
        synced: false,
        message: String::new(),
    };
    save(&plan.scope.app, &record)?;
    run(&mut record, state, cancel, &progress, backend)?;
    Ok(record)
}
fn same_roots(a: &[SourceRoot], b: &[SourceRoot]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.id == b.id && key(&a.path) == key(&b.path))
}

fn verify(path: &Path, expected: &Snapshot) -> Result<()> {
    ensure!(
        snapshot(path)? == *expected,
        "內容與紀錄不同，保留資料並停止：{}",
        path.display()
    );
    Ok(())
}
fn validate_transfer(scope: &Scope, t: &Transfer) -> Result<()> {
    storage::ensure_safe_path(&t.from)?;
    ensure!(
        scope.roots.iter().any(|r| within(&t.from, &r.path))
            && !scope.roots.iter().any(|r| within(&r.path, &t.from)),
        "來源位置已不安全"
    );
    ensure!(
        !scope.internal(&t.from) && !within(&scope.app, &t.from),
        "不可操作內部資料"
    );
    if let Some(to) = &t.to {
        scope.destination(to.parent().context("缺少目的父目錄")?)?;
        storage::ensure_safe_path(to)?;
        ensure!(
            !within(to, &t.from) && !scope.internal(to),
            "不安全的目的位置"
        );
        ensure!(
            t.stage.parent() == to.parent()
                && t.stage
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with(TEMP_PREFIX)),
            "不安全的暫存位置"
        );
        storage::ensure_safe_path(&t.stage)?;
    }
    // Never trust relative paths loaded from a journal as filesystem commands.
    ensure!(!t.contents.0.is_empty(), "缺少快照");
    for e in &t.contents.0 {
        ensure!(
            e.relative
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_))),
            "紀錄包含不安全的相對路徑"
        );
    }
    Ok(())
}
fn run(
    record: &mut Record,
    state: &mut AppState,
    cancel: &AtomicBool,
    progress: &impl Fn(&str),
    backend: &dyn FileBackend,
) -> Result<()> {
    // Source registrations may legitimately change between a move and undo.
    // Revalidate the actual paths against the current roots, not old root IDs.
    record.scope.roots = state.sources.clone();
    let app = record.scope.app.clone();
    record.synced = false;
    save(&app, record)?;
    for n in 0..record.items.len() {
        let mut transfer = if record.undoing {
            let Some(t) = record.items[n].undo.clone() else {
                continue;
            };
            t
        } else {
            record.items[n].forward.clone()
        };
        if transfer.phase.terminal() {
            continue;
        }
        if cancel.load(Ordering::Relaxed) {
            record.message = "已在安全階段暫停；可恢復，或結束尚未開始的項目".into();
            break;
        }
        progress(&format!(
            "{} / {} · {}",
            n + 1,
            record.items.len(),
            transfer.from.display()
        ));
        let result = (|| {
            validate_transfer(&record.scope, &transfer)?;
            loop {
                if cancel.load(Ordering::Relaxed) {
                    bail!("已在安全階段暫停，可恢復操作");
                }
                let done = step(&mut transfer, backend)?;
                if record.undoing {
                    record.items[n].undo = Some(transfer.clone());
                } else {
                    record.items[n].forward = transfer.clone();
                }
                save(&app, record)?;
                if done {
                    break;
                }
            }
            Ok::<_, anyhow::Error>(())
        })();
        // A stage transition is always saved before the destructive next step.
        if record.undoing {
            record.items[n].undo = Some(transfer);
        } else {
            record.items[n].forward = transfer;
        }
        match result {
            Ok(()) => {
                record.items[n].message = "完成".into();
                record.message = "操作完成".into();
            }
            Err(e) => {
                record.items[n].message = format!("{e:#}");
                record.message = format!("部分操作未完成：{e:#}");
                save(&app, record)?;
                break;
            }
        }
        save(&app, record)?;
    }
    if !record.pending() {
        record.message = format!("操作完成 · {} 項成功", record.completed());
    }
    save(&app, record)?;
    sync_state(record, state)?;
    Ok(())
}
fn step(t: &mut Transfer, backend: &dyn FileBackend) -> Result<bool> {
    match t.phase {
        Phase::Pending => {
            verify(&t.from, &t.contents)?;
            if let Some(to) = &t.to {
                ensure!(!occupied(to)?, "目的位置已存在");
                t.phase = if backend.force_copy() {
                    Phase::Copying
                } else {
                    Phase::Renaming
                };
            } else {
                t.phase = Phase::Recycling;
            }
        }
        Phase::Renaming => {
            let to = t.to.as_ref().unwrap();
            if !t.from.exists() {
                verify(to, &t.contents)?;
                t.phase = Phase::Done;
            } else {
                verify(&t.from, &t.contents)?;
                ensure!(!occupied(to)?, "目的位置已存在，來源保留");
                match super::platform::rename(&t.from, to) {
                    Ok(()) => t.phase = Phase::Done,
                    Err(e) if super::platform::cross_device(&e) => t.phase = Phase::Copying,
                    Err(e) => return Err(e),
                }
            }
        }
        Phase::Copying => {
            verify(&t.from, &t.contents)?;
            ensure!(!occupied(t.to.as_ref().unwrap())?, "目的位置已存在");
            copy_staged(t)?;
            verify(&t.stage, &t.contents)?;
            verify(&t.from, &t.contents)?;
            t.phase = Phase::Publishing;
        }
        Phase::Publishing => {
            let to = t.to.as_ref().unwrap();
            verify(&t.from, &t.contents)?;
            if t.stage.exists() {
                verify(&t.stage, &t.contents)?;
                ensure!(!occupied(to)?, "目的位置已存在");
                super::platform::rename(&t.stage, to)?;
            } else {
                verify(to, &t.contents)?;
            }
            t.phase = Phase::Cleaning;
        }
        Phase::Cleaning => {
            verify(t.to.as_ref().unwrap(), &t.contents)?;
            clean_source(t)?;
            t.phase = Phase::Done;
        }
        Phase::Recycling => {
            // Absence after a crash is not proof of recycling. Keep an explicit
            // unresolved result instead of silently reporting successful deletion.
            ensure!(
                t.from.exists(),
                "回收結果不明：請檢查 Windows 資源回收筒，再結束此項"
            );
            verify(&t.from, &t.contents)?;
            backend.recycle(&t.from)?;
            t.phase = Phase::Done;
        }
        Phase::Done | Phase::Skipped => return Ok(true),
    }
    Ok(t.phase.terminal())
}
fn copy_staged(t: &Transfer) -> Result<()> {
    // Stage is a unique journal-owned name. Existing entries must be a valid
    // prefix/subset of our manifest; unrelated entries are never overwritten.
    if t.stage.exists() {
        let actual = snapshot(&t.stage)?;
        for e in &actual.0 {
            let expected = t
                .contents
                .0
                .iter()
                .find(|x| x.relative == e.relative)
                .context("暫存包含不明檔案")?;
            ensure!(
                e.directory == expected.directory && e.bytes <= expected.bytes,
                "暫存內容已被外部修改"
            );
            if !e.directory && e.hash != expected.hash {
                ensure!(
                    is_prefix(
                        &entry_path(&t.stage, &e.relative),
                        &entry_path(&t.from, &e.relative)
                    )?,
                    "暫存內容已被外部修改"
                );
            }
        }
    }
    for e in &t.contents.0 {
        let target = entry_path(&t.stage, &e.relative);
        storage::ensure_safe_path(&target)?;
        if e.directory {
            if !target.exists() {
                fs::create_dir(&target)?;
            }
            continue;
        }
        if target.exists() && storage::hash_file(&target)? == e.hash {
            continue;
        }
        let mut input = fs::File::open(entry_path(&t.from, &e.relative))?;
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&target)?;
        std::io::copy(&mut input, &mut output)?;
        output.flush()?;
        output.sync_all()?;
    }
    Ok(())
}
fn is_prefix(part: &Path, original: &Path) -> Result<bool> {
    let mut a = fs::File::open(part)?;
    let mut b = fs::File::open(original)?;
    let mut x = [0u8; 65536];
    let mut y = [0u8; 65536];
    loop {
        let n = a.read(&mut x)?;
        if n == 0 {
            return Ok(true);
        }
        if b.read_exact(&mut y[..n]).is_err() || x[..n] != y[..n] {
            return Ok(false);
        }
    }
}
fn clean_source(t: &Transfer) -> Result<()> {
    if !t.from.exists() {
        return Ok(());
    }
    let remaining = snapshot(&t.from)?;
    ensure!(
        remaining.0.iter().all(|e| t.contents.0.contains(e)),
        "來源已有外部新增或修改，保留雙方資料"
    );
    let mut entries = remaining.0;
    entries.sort_by_key(|e| std::cmp::Reverse(e.relative.components().count()));
    for e in entries {
        let path = entry_path(&t.from, &e.relative);
        storage::ensure_safe_path(&path)?;
        if e.directory {
            fs::remove_dir(&path)?;
        } else {
            ensure!(
                storage::hash_file(&path)? == e.hash,
                "來源在清理時改變，已停止"
            );
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}
pub fn recover(
    app: &Path,
    id: &str,
    state: &mut AppState,
    cancel: &AtomicBool,
    progress: impl Fn(&str),
) -> Result<Record> {
    recover_with(app, id, state, cancel, progress, &NativeBackend)
}
pub fn recover_with(
    app: &Path,
    id: &str,
    state: &mut AppState,
    cancel: &AtomicBool,
    progress: impl Fn(&str),
    backend: &dyn FileBackend,
) -> Result<Record> {
    let mut r = records(app)?
        .into_iter()
        .find(|r| r.id == id)
        .context("找不到紀錄")?;
    run(&mut r, state, cancel, &progress, backend)?;
    Ok(r)
}
pub fn undo_latest(
    app: &Path,
    state: &mut AppState,
    cancel: &AtomicBool,
    progress: impl Fn(&str),
) -> Result<Record> {
    ensure!(!blocked(app)?, "請先處理未完成的來源操作");
    let mut r = records(app)?
        .into_iter()
        .find(Record::can_undo)
        .context("沒有可復原的搬移")?;
    crate::rename::check_restore(app, &r.id)?;
    r.scope.roots = state.sources.clone();
    for i in &mut r.items {
        if i.forward.phase == Phase::Done {
            let from = i.forward.to.clone().context("搬移紀錄缺少目的位置")?;
            verify(&from, &i.forward.contents)?;
            ensure!(
                !occupied(&i.forward.from)?,
                "原位置已被占用：{}",
                i.forward.from.display()
            );
            i.undo = Some(Transfer {
                from,
                to: Some(i.forward.from.clone()),
                stage: i
                    .forward
                    .from
                    .parent()
                    .unwrap()
                    .join(format!("{TEMP_PREFIX}{}-undo", uuid::Uuid::new_v4())),
                contents: i.forward.contents.clone(),
                phase: Phase::Pending,
            });
            validate_transfer(&r.scope, i.undo.as_ref().unwrap())?;
        }
    }
    r.undoing = true;
    r.synced = false;
    save(app, &r)?;
    run(&mut r, state, cancel, &progress, &NativeBackend)?;
    Ok(r)
}
/// Finish untouched entries after cancellation; never discard a partially moved item.
pub fn finish_pending(app: &Path, id: &str, state: &mut AppState) -> Result<Record> {
    let mut r = records(app)?
        .into_iter()
        .find(|r| r.id == id)
        .context("找不到紀錄")?;
    ensure!(!r.undoing, "復原中的搬移請使用恢復／重試，不能捨棄剩餘項目");
    for i in &mut r.items {
        let t = if r.undoing {
            i.undo.as_mut()
        } else {
            Some(&mut i.forward)
        };
        if let Some(t) = t {
            let unchanged = matches!(t.phase, Phase::Renaming | Phase::Recycling)
                && t.from.exists()
                && snapshot(&t.from)? == t.contents;
            ensure!(
                t.phase.terminal()
                    || t.phase == Phase::Pending
                    || unchanged
                    || (t.phase == Phase::Recycling && !t.from.exists()),
                "此項已開始搬移，必須恢復操作"
            );
            if !t.phase.terminal() {
                t.phase = Phase::Skipped;
                i.message = "已結束；未完成的回收結果請以 Windows 資源回收筒為準".into();
            }
        }
    }
    r.message = "已結束未開始／結果不明項目；已完成結果保留".into();
    r.synced = false;
    save(app, &r)?;
    sync_state(&mut r, state)?;
    Ok(r)
}
pub fn apply_changes(
    state: &mut AppState,
    changes: &[(PathBuf, Option<PathBuf>)],
) -> std::collections::HashMap<String, Option<String>> {
    let mut ids = std::collections::HashMap::new();
    state.assets.retain_mut(|a| {
        let Some((from, to)) = changes.iter().find(|(from, _)| within(&a.path, from)) else {
            return true;
        };
        let old = a.id.clone();
        let Some(to) = to else {
            ids.insert(old, None);
            return false;
        };
        a.path = relocated(&a.path, from, to).unwrap();
        if let Some(r) = state.sources.iter().find(|r| within(&a.path, &r.path)) {
            a.source_id = r.id.clone();
            a.label = relocated(&a.path, &r.path, Path::new(""))
                .unwrap()
                .to_string_lossy()
                .to_string();
        }
        for info in a.slots.iter_mut().flatten().chain(a.original.iter_mut()) {
            if let Some(p) = relocated(&info.path, from, to) {
                info.path = p;
            }
        }
        // Match scan::scan's canonical, verbatim Windows path ID.
        a.id = storage::hash_bytes(
            storage::path_key(&fs::canonicalize(&a.path).unwrap_or_else(|_| a.path.clone()))
                .as_bytes(),
        );
        a.suggested = crate::scan::suggest(&a.path);
        a.online = a.path.exists();
        ids.insert(old, Some(a.id.clone()));
        true
    });
    state.mappings.retain_mut(|m| match ids.get(&m.asset_id) {
        Some(Some(id)) => {
            m.asset_id = id.clone();
            true
        }
        Some(None) => false,
        None => true,
    });
    ids
}
pub fn sync_state(record: &mut Record, state: &mut AppState) -> Result<()> {
    if record.synced {
        return Ok(());
    }
    let mut updated = state.clone();
    apply_changes(&mut updated, &record.changes());
    storage::write_json(&record.scope.app.join("state.json"), &updated)?;
    *state = updated;
    record.synced = true;
    save(&record.scope.app, record)
}
pub fn sync_pending(app: &Path, state: &mut AppState) -> Result<()> {
    let mut all = records(app)?;
    all.reverse();
    for mut r in all {
        sync_state(&mut r, state)?;
    }
    Ok(())
}

/// Refresh queued asset snapshots while preserving explicit deployment targets.
pub fn update_queue(
    queue: &mut Vec<DeploymentRequest>,
    changes: &[(PathBuf, Option<PathBuf>)],
    state: &AppState,
) {
    queue.retain_mut(|request| {
        let Some((from, to)) = changes
            .iter()
            .find(|(from, _)| within(&request.asset.path, from))
        else {
            return true;
        };
        let Some(to) = to else {
            return false;
        };
        let path = relocated(&request.asset.path, from, to).unwrap();
        if let Some(asset) = state.assets.iter().find(|a| key(&a.path) == key(&path)) {
            request.asset = asset.clone();
            true
        } else {
            false
        }
    });
}
