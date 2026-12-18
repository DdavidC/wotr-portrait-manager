use crate::{imaging, model::*, storage};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Action {
    Create,
    Replace,
    Same,
    Skip,
    Keep,
}
impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Create => "新增",
            Self::Replace => "備份並覆寫",
            Self::Same => "相同，略過",
            Self::Skip => "衝突，略過整組",
            Self::Keep => "保留既有可選圖片",
        }
    }
    fn writes(self) -> bool {
        matches!(self, Self::Create | Self::Replace)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlannedFile {
    pub source: Option<PathBuf>,
    pub dest: PathBuf,
    pub before: Option<String>,
    pub after: Option<String>,
    pub action: Action,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeploymentPlan {
    pub root: PathBuf,
    pub files: Vec<PlannedFile>,
    pub warnings: Vec<String>,
}
impl DeploymentPlan {
    pub fn changes(&self) -> usize {
        self.files.iter().filter(|f| f.action.writes()).count()
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Status {
    Preparing,
    Applying,
    Committed,
    RollingBack,
    RolledBack,
    Undoing,
    Undone,
    Conflict,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JournalFile {
    pub planned: PlannedFile,
    pub backup: Option<PathBuf>,
    pub staged: PathBuf,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeploymentRecord {
    pub version: u32,
    pub id: String,
    pub timestamp: u64,
    pub status: Status,
    pub files: Vec<JournalFile>,
    pub root: PathBuf,
    pub message: String,
    #[serde(default)]
    pub restoring_undo: bool,
}
pub fn target_path(root: &Path, target: &TargetSpec) -> Result<PathBuf> {
    storage::validate_name(&target.name)?;
    if target
        .name
        .to_lowercase()
        .starts_with(&ROLE_PREFIX.to_lowercase())
    {
        bail!("名稱請勿包含角色前綴，指定角色時由工具自動加入");
    }
    let folder = match target.kind {
        TargetKind::Npc => "Portraits - Npc",
        _ => "Portraits",
    };
    let name = if target.kind == TargetKind::Character {
        format!("{ROLE_PREFIX}{}", target.name)
    } else {
        target.name.clone()
    };
    let path = root.join(folder).join(name);
    storage::ensure_safe_path(&path)?;
    Ok(path)
}
fn current_hash(path: &Path) -> Result<Option<String>> {
    storage::ensure_safe_path(path)?;
    match fs::metadata(path) {
        Ok(m) if m.is_file() => Ok(Some(storage::hash_file(path)?)),
        Ok(_) => bail!("目標不是一般檔案：{}", path.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn check_variant(dir: &Path) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        if p.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("current"))
            && !p
                .file_stem()
                .is_some_and(|s| s.eq_ignore_ascii_case("root"))
        {
            bail!(
                "{} 使用子版本標記 {}；請先在 Mod 中選回根目錄版本",
                dir.display(),
                entry.file_name().to_string_lossy()
            );
        }
    }
    Ok(())
}
pub fn plan(root: &Path, requests: &[DeploymentRequest]) -> Result<DeploymentPlan> {
    storage::ensure_safe_path(root)?;
    let mut output = DeploymentPlan {
        root: root.to_path_buf(),
        files: vec![],
        warnings: vec![],
    };
    let mut targets = HashSet::new();
    for request in requests {
        let asset = &request.asset;
        if !asset.online || asset.is_original() {
            bail!("{}：來源離線或尚未製作為肖像組", asset.label);
        }
        let dest = target_path(root, &request.target)?;
        if !targets.insert(storage::path_key(&dest)) {
            bail!("同一批次有重複目標：{}", dest.display());
        }
        if request.target.kind != TargetKind::General {
            check_variant(&dest)?;
        }
        let mut group = vec![];
        let mut conflict = false;
        for slot in Slot::ALL {
            let target = dest.join(slot.name());
            let before = current_hash(&target)?;
            if let Some(info) = &asset.slots[slot.index()] {
                storage::ensure_safe_path(&info.path)?;
                if target.exists() && fs::canonicalize(&target)? == fs::canonicalize(&info.path)? {
                    bail!("來源與目標相同：{}", target.display());
                }
                if storage::path_key(&target) == storage::path_key(&info.path) {
                    bail!("來源與目標相同");
                }
                let (image, png) = imaging::decode(&info.path)
                    .with_context(|| format!("{} 無法解碼", info.path.display()))?;
                if !png {
                    bail!("{} 不是 PNG，請先另存轉換", info.path.display());
                }
                if (image.width(), image.height()) != slot.size() {
                    output
                        .warnings
                        .push(format!("{} 尺寸非標準，將原樣複製", info.path.display()));
                }
                let after = storage::hash_file(&info.path)?;
                let action = match &before {
                    None => Action::Create,
                    Some(h) if *h == after => Action::Same,
                    Some(_) => {
                        conflict = true;
                        Action::Replace
                    }
                };
                group.push(PlannedFile {
                    source: Some(info.path.clone()),
                    dest: target,
                    before,
                    after: Some(after),
                    action,
                });
            } else {
                if request.target.kind != TargetKind::Npc || slot == Slot::Medium {
                    bail!("{} 缺少必要的 {}", asset.label, slot.name());
                }
                if before.is_some() {
                    group.push(PlannedFile {
                        source: None,
                        dest: target,
                        before,
                        after: None,
                        action: Action::Keep,
                    });
                }
            }
        }
        if conflict && request.conflict == Conflict::Skip {
            for f in &mut group {
                if f.action.writes() {
                    f.action = Action::Skip;
                }
            }
        }
        output.files.extend(group);
    }
    Ok(output)
}
fn journal_path(dir: &Path, id: &str) -> PathBuf {
    dir.join("history").join(id).join("record.json")
}
fn save(dir: &Path, r: &DeploymentRecord) -> Result<()> {
    storage::write_json(&journal_path(dir, &r.id), r)
}
fn validate_record(dir: &Path, r: &DeploymentRecord) -> Result<()> {
    if r.version != VERSION {
        bail!("不支援的操作紀錄版本");
    }
    uuid::Uuid::parse_str(&r.id)?;
    storage::ensure_safe_path(&r.root)?;
    let history = dir.join("history").join(&r.id);
    for f in &r.files {
        storage::ensure_safe_path(&f.planned.dest)?;
        let relative = f
            .planned
            .dest
            .strip_prefix(&r.root)
            .context("操作紀錄目標超出根目錄")?;
        let parts: Vec<_> = relative.components().collect();
        if parts.len() != 3
            || !matches!(
                parts[0].as_os_str().to_str(),
                Some("Portraits" | "Portraits - Npc")
            )
            || !Slot::ALL.iter().any(|s| {
                relative
                    .file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case(s.name()))
            })
        {
            bail!("不合法的操作紀錄目標");
        }
        for p in std::iter::once(&f.staged).chain(f.backup.iter()) {
            storage::ensure_safe_path(p)?;
            if p.parent() != Some(history.as_path()) {
                bail!("操作紀錄備份路徑超出範圍");
            }
        }
    }
    Ok(())
}
pub fn execute(dir: &Path, plan: &DeploymentPlan) -> Result<DeploymentRecord> {
    crate::rename::ensure_ready(dir)?;
    storage::ensure_safe_path(dir)?;
    let previous = records(dir)?;
    if previous.iter().any(|r| needs_recovery(&r.status)) {
        bail!("請先處理未完成操作，再進行新部署");
    }
    if plan.changes() == 0 {
        bail!("沒有需要寫入的檔案");
    }
    // Revalidate all previewed files, including skipped/kept files.
    for f in &plan.files {
        if current_hash(&f.dest)? != f.before {
            bail!("預覽後目標已變更，請重新預覽：{}", f.dest.display());
        }
        if let Some(source) = &f.source {
            storage::ensure_safe_path(source)?;
            if Some(storage::hash_file(source)?) != f.after {
                bail!("預覽後來源已變更：{}", source.display());
            }
        }
        check_variant(f.dest.parent().context("缺少目標目錄")?)?;
    }
    let id = uuid::Uuid::new_v4().to_string();
    let workspace = dir.join("history").join(&id);
    fs::create_dir_all(&workspace)?;
    let timestamp = (SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64).max(
        previous
            .first()
            .map_or(0, |r| r.timestamp.saturating_add(1)),
    );
    let mut record = DeploymentRecord {
        version: VERSION,
        id,
        timestamp,
        status: Status::Preparing,
        files: vec![],
        root: plan.root.clone(),
        message: String::new(),
        restoring_undo: false,
    };
    save(dir, &record)?;
    let preparation: Result<()> = (|| {
        for (i, file) in plan.files.iter().filter(|f| f.action.writes()).enumerate() {
            let staged = workspace.join(format!("{i}.new"));
            storage::durable_copy(file.source.as_ref().context("缺少來源")?, &staged)?;
            if Some(storage::hash_file(&staged)?) != file.after {
                bail!("複製期間來源改變");
            }
            let backup = if file.before.is_some() {
                let p = workspace.join(format!("{i}.bak"));
                storage::durable_copy(&file.dest, &p)?;
                if Some(storage::hash_file(&p)?) != file.before {
                    bail!("備份期間目標改變");
                }
                Some(p)
            } else {
                None
            };
            record.files.push(JournalFile {
                planned: file.clone(),
                backup,
                staged,
            });
            save(dir, &record)?;
        }
        Ok(())
    })();
    if let Err(e) = preparation {
        record.status = Status::RolledBack;
        record.message = format!("準備失敗，未寫入遊戲目錄：{e}");
        save(dir, &record)?;
        return Err(e);
    }
    validate_record(dir, &record)?;
    record.status = Status::Applying;
    save(dir, &record)?;
    let application: Result<()> = (|| {
        for file in &record.files {
            if current_hash(&file.planned.dest)? != file.planned.before {
                bail!("寫入前目標已變更：{}", file.planned.dest.display());
            }
            storage::atomic_write(&file.planned.dest, &fs::read(&file.staged)?)?;
            if current_hash(&file.planned.dest)? != file.planned.after {
                bail!("寫入後校驗失敗");
            }
        }
        Ok(())
    })();
    if let Err(e) = application {
        record.message = format!("部署失敗：{e}");
        let recovery = restore(dir, &mut record, false);
        bail!(
            "{e}；回復結果：{}",
            recovery
                .map(|_| "已回復".to_string())
                .unwrap_or_else(|e| e.to_string())
        );
    }
    record.status = Status::Committed;
    record.message = format!("已部署 {} 個圖片檔案", record.files.len());
    save(dir, &record)?;
    Ok(record)
}
fn restore(dir: &Path, record: &mut DeploymentRecord, undo: bool) -> Result<()> {
    validate_record(dir, record)?;
    record.restoring_undo = undo;
    record.status = if undo {
        Status::Undoing
    } else {
        Status::RollingBack
    };
    save(dir, record)?;
    let result: Result<()> = (|| {
        // Preflight the entire restore, so an external edit does not cause a partial undo.
        for file in &record.files {
            let current = current_hash(&file.planned.dest)?;
            if current != file.planned.before && current != file.planned.after {
                bail!(
                    "檔案已被外部修改，停止還原：{}",
                    file.planned.dest.display()
                );
            }
            if let Some(p) = &file.backup
                && Some(storage::hash_file(p)?) != file.planned.before
            {
                bail!("備份校驗失敗：{}", p.display());
            }
        }
        for file in record.files.iter().rev() {
            let current = current_hash(&file.planned.dest)?;
            if current == file.planned.before {
                continue;
            }
            if current != file.planned.after {
                bail!("還原期間檔案改變：{}", file.planned.dest.display());
            }
            match &file.backup {
                Some(p) => storage::atomic_write(&file.planned.dest, &fs::read(p)?)?,
                None => {
                    fs::remove_file(&file.planned.dest)?;
                }
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            record.status = if undo {
                Status::Undone
            } else {
                Status::RolledBack
            };
            record.message = "圖片檔案已還原；空目錄保留".into();
            save(dir, record)
        }
        Err(e) => {
            record.status = Status::Conflict;
            record.message = format!("{e}");
            save(dir, record)?;
            Err(e)
        }
    }
}
pub fn needs_recovery(status: &Status) -> bool {
    matches!(
        status,
        Status::Preparing
            | Status::Applying
            | Status::RollingBack
            | Status::Undoing
            | Status::Conflict
    )
}
pub fn records(dir: &Path) -> Result<Vec<DeploymentRecord>> {
    let path = dir.join("history");
    if !path.exists() {
        return Ok(vec![]);
    }
    let mut output = vec![];
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let path = entry.path().join("record.json");
        if path.is_file() {
            let r: DeploymentRecord = storage::read_json(&path)?;
            validate_record(dir, &r)?;
            output.push(r);
        }
    }
    output.sort_by(|a, b| b.timestamp.cmp(&a.timestamp).then_with(|| b.id.cmp(&a.id)));
    Ok(output)
}
pub fn undo_latest(dir: &Path) -> Result<DeploymentRecord> {
    let history = records(dir)?;
    if history.iter().any(|r| needs_recovery(&r.status)) {
        bail!("請先處理未完成操作");
    }
    let mut r = history
        .into_iter()
        .find(|r| r.status == Status::Committed)
        .context("沒有可還原的部署")?;
    if crate::rename::check_restore(dir, &r.id)? {
        // A fresh undo must not mistake a missing image for a completed step
        // of an interrupted restore. Keep the entire batch available for retry.
        validate_record(dir, &r)?;
        for file in &r.files {
            if current_hash(&file.planned.dest)? != file.planned.after {
                bail!(
                    "改回原名後圖片內容不符，停止還原：{}",
                    file.planned.dest.display()
                );
            }
        }
    }
    restore(dir, &mut r, true)?;
    Ok(r)
}
pub fn recover(dir: &Path, id: &str) -> Result<DeploymentRecord> {
    uuid::Uuid::parse_str(id)?;
    let mut r: DeploymentRecord = storage::read_json(&journal_path(dir, id))?;
    if !needs_recovery(&r.status) {
        bail!("此紀錄不需要恢復");
    }
    if r.status == Status::Preparing {
        validate_record(dir, &r)?;
        r.status = Status::RolledBack;
        r.message = "準備階段中斷，未寫入遊戲圖片".into();
        save(dir, &r)?;
    } else {
        let undo = r.status == Status::Undoing || r.restoring_undo;
        restore(dir, &mut r, undo)?;
    }
    Ok(r)
}
