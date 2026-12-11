use crate::model::{AppState, VERSION};
use anyhow::{Context, Result, bail};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};

pub fn app_dir() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("找不到 LOCALAPPDATA")?)
            .join("WotrPortraitManager"),
    )
}
pub fn hash_bytes(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub fn hash_file(path: &Path) -> Result<String> {
    let mut file = File::open(path).with_context(|| format!("讀取 {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}
/// Copy bytes without inheriting read-only attributes or hardlink identity.
pub fn durable_copy(source: &Path, dest: &Path) -> Result<()> {
    let mut input = File::open(source)?;
    let mut output = File::create(dest)?;
    std::io::copy(&mut input, &mut output)?;
    output.sync_all()?;
    Ok(())
}
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    serde_json::from_slice(&fs::read(path)?).with_context(|| format!("無法讀取 {}", path.display()))
}
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    atomic_write(path, &serde_json::to_vec_pretty(value)?)
}
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().context("缺少父目錄")?;
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(".wpm-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut file = File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
pub fn load_state(dir: &Path) -> Result<AppState> {
    let p = dir.join("state.json");
    if !p.exists() {
        return Ok(AppState::default());
    }
    let s: AppState = read_json(&p)?;
    if s.version != VERSION {
        bail!("不支援的設定版本 {}，請保留原檔並使用相容版本", s.version);
    }
    Ok(s)
}
pub fn path_key(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").to_lowercase()
}
pub fn is_link(path: &Path) -> Result<bool> {
    let m = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        Ok(m.file_attributes() & 0x400 != 0)
    }
    #[cfg(not(windows))]
    {
        Ok(m.file_type().is_symlink())
    }
}
pub fn ensure_safe_path(path: &Path) -> Result<()> {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        bail!("需要不含跳脫的絕對路徑：{}", path.display());
    }
    for p in path.ancestors() {
        match fs::symlink_metadata(p) {
            Ok(_) if is_link(p)? => bail!("不支援連結或接合點：{}", p.display()),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
pub fn validate_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.trim() != name
        || name.ends_with('.')
        || name.chars().count() > 100
        || name.chars().any(|c| c < ' ' || "<>:\"/\\|?*".contains(c))
    {
        bail!("名稱不可為空、超過 100 字、含路徑符號，或以空白／句點結尾");
    }
    let stem = name.split('.').next().unwrap_or("").to_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "." | "..")
        || ["COM", "LPT"].iter().any(|p| {
            stem.strip_prefix(p).is_some_and(|s| {
                matches!(
                    s,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        })
    {
        bail!("Windows 保留名稱：{name}");
    }
    Ok(())
}
