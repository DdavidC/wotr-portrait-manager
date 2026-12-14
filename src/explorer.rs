use crate::{
    deploy,
    model::{AppState, TargetSpec},
    storage,
};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub enum Location {
    Folder(PathBuf),
    File(PathBuf),
    Game { root: PathBuf, path: PathBuf },
}

impl Location {
    pub fn shortcuts(state: &AppState) -> [(&'static str, Self); 5] {
        let game = |root: &Path, sub: &str| Self::Game {
            root: root.to_owned(),
            path: if sub.is_empty() {
                root.to_owned()
            } else {
                root.join(sub)
            },
        };
        [
            ("遊戲使用者資料", game(&state.game_data, "")),
            ("一般／角色肖像", game(&state.game_data, "Portraits")),
            ("NPC 肖像", game(&state.game_data, "Portraits - Npc")),
            ("遊戲安裝目錄", game(&state.game_install, "")),
            ("Mods 目錄", game(&state.game_install, "Mods")),
        ]
    }

    pub fn target(root: &Path, target: &TargetSpec) -> Result<Self> {
        Ok(Self::Game {
            root: root.to_path_buf(),
            path: deploy::target_path(root, target)?,
        })
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::Folder(p) | Self::File(p) | Self::Game { path: p, .. } => p,
        }
    }

    pub fn resolve(&self) -> Result<&Path> {
        let mut current = self.path();
        storage::ensure_safe_path(current)?;
        if let Self::Game { root, .. } = self {
            storage::ensure_safe_path(root)?;
            ensure!(current.starts_with(root), "目標超出遊戲根目錄");
        }
        loop {
            match fs::metadata(current) {
                Ok(meta) => {
                    if matches!(self, Self::File(_)) {
                        ensure!(meta.is_file(), "找不到原圖檔案：{}", current.display());
                    } else {
                        ensure!(meta.is_dir(), "指定位置不是目錄：{}", current.display());
                    }
                    return Ok(current);
                }
                Err(err) if err.kind() == ErrorKind::NotFound => {
                    if let Self::Game { root, .. } = self {
                        ensure!(
                            current != root,
                            "遊戲根目錄不存在，請檢查遊戲路徑設定：{}",
                            root.display()
                        );
                        current = current.parent().context("無法解析上層目錄")?;
                    } else {
                        anyhow::bail!("來源離線或已移除，請重新掃描：{}", current.display());
                    }
                }
                Err(err) => {
                    return Err(err).with_context(|| format!("無法存取 {}", current.display()));
                }
            }
        }
    }

    pub fn open(&self) -> Result<String> {
        let path = self.resolve()?;
        shell_open(path, matches!(self, Self::File(_)))
            .with_context(|| format!("檔案總管無法開啟 {}", path.display()))?;
        Ok(match self {
            Self::Game {
                path: requested, ..
            } if requested != path => format!("指定目錄尚未建立，已開啟上層：{}", path.display()),
            Self::Game { .. } => format!("已開啟 {}，手動修改後請更新部署預覽", path.display()),
            _ => format!("手動修改後請重新掃描來源 · {}", path.display()),
        })
    }
}

#[cfg(windows)]
fn shell_open(path: &Path, select: bool) -> Result<()> {
    use windows::{
        Win32::{
            System::Com::*,
            UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
        },
        core::{HSTRING, PCWSTR, w},
    };
    // The Shell expects regular DOS / UNC paths, not canonical verbatim prefixes.
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    let unc: Vec<_> = r"\\?\UNC\".encode_utf16().collect();
    let prefix: Vec<_> = r"\\?\".encode_utf16().collect();
    let name = if let Some(rest) = wide.strip_prefix(unc.as_slice()) {
        HSTRING::from_wide(&[&wide[..2], rest].concat())
    } else {
        HSTRING::from_wide(wide.strip_prefix(prefix.as_slice()).unwrap_or(&wide))
    };
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _apartment = Apartment;
        if select {
            let mut pidl = std::ptr::null_mut();
            SHParseDisplayName(&name, None, &mut pidl, 0, None)?;
            // A single absolute PIDL and no children selects the item in its parent.
            let result = SHOpenFolderAndSelectItems(pidl, None, 0);
            CoTaskMemFree(Some(pidl.cast()));
            result?;
        } else {
            let code = ShellExecuteW(
                None,
                w!("explore"),
                &name,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
            .0 as isize;
            ensure!(code > 32, "Windows Shell 錯誤 {code}");
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn shell_open(_: &Path, _: bool) -> Result<()> {
    anyhow::bail!("此功能需要 Windows 檔案總管")
}
