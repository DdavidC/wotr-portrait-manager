use anyhow::Result;
use std::path::Path;

#[cfg(windows)]
pub fn rename(from: &Path, to: &Path) -> Result<()> {
    use windows::{
        Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW},
        core::HSTRING,
    };
    // No REPLACE_EXISTING and no COPY_ALLOWED: collision-safe, same-volume only.
    unsafe {
        MoveFileExW(
            &HSTRING::from(from.as_os_str()),
            &HSTRING::from(to.as_os_str()),
            MOVE_FILE_FLAGS(0),
        )?;
    }
    Ok(())
}
#[cfg(not(windows))]
pub fn rename(from: &Path, to: &Path) -> Result<()> {
    anyhow::ensure!(!to.exists(), "目的位置已存在");
    std::fs::rename(from, to)?;
    Ok(())
}
pub fn cross_device(error: &anyhow::Error) -> bool {
    #[cfg(windows)]
    {
        error
            .downcast_ref::<windows::core::Error>()
            .is_some_and(|e| e.code() == windows::core::HRESULT::from_win32(17))
    }
    #[cfg(not(windows))]
    {
        error
            .downcast_ref::<std::io::Error>()
            .is_some_and(|e| e.raw_os_error() == Some(18))
    }
}

#[cfg(windows)]
mod recycle {
    #![allow(non_snake_case)]
    use super::*;
    use anyhow::Context;
    use std::sync::{Arc, Mutex};
    use windows::{
        Win32::{Foundation::E_ABORT, System::Com::*, UI::Shell::*},
        core::*,
    };

    #[implement(IFileOperationProgressSink)]
    struct Sink {
        result: Arc<Mutex<Option<bool>>>,
    }
    impl IFileOperationProgressSink_Impl for Sink_Impl {
        fn StartOperations(&self) -> windows::core::Result<()> {
            Ok(())
        }
        fn FinishOperations(&self, _: HRESULT) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreDeleteItem(&self, flags: u32, _: Ref<'_, IShellItem>) -> windows::core::Result<()> {
            if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
                return Err(Error::new(E_ABORT, "無法回收，已拒絕永久刪除"));
            }
            Ok(())
        }
        fn PostDeleteItem(
            &self,
            _: u32,
            _: Ref<'_, IShellItem>,
            hr: HRESULT,
            new: Ref<'_, IShellItem>,
        ) -> windows::core::Result<()> {
            *self.result.lock().unwrap() = Some(hr.is_ok() && !new.is_null());
            Ok(())
        }
        fn PreRenameItem(
            &self,
            _: u32,
            _: Ref<'_, IShellItem>,
            _: &PCWSTR,
        ) -> windows::core::Result<()> {
            Err(E_ABORT.into())
        }
        fn PostRenameItem(
            &self,
            _: u32,
            _: Ref<'_, IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<'_, IShellItem>,
        ) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreMoveItem(
            &self,
            _: u32,
            _: Ref<'_, IShellItem>,
            _: Ref<'_, IShellItem>,
            _: &PCWSTR,
        ) -> windows::core::Result<()> {
            Err(E_ABORT.into())
        }
        fn PostMoveItem(
            &self,
            _: u32,
            _: Ref<'_, IShellItem>,
            _: Ref<'_, IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<'_, IShellItem>,
        ) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreCopyItem(
            &self,
            _: u32,
            _: Ref<'_, IShellItem>,
            _: Ref<'_, IShellItem>,
            _: &PCWSTR,
        ) -> windows::core::Result<()> {
            Err(E_ABORT.into())
        }
        fn PostCopyItem(
            &self,
            _: u32,
            _: Ref<'_, IShellItem>,
            _: Ref<'_, IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<'_, IShellItem>,
        ) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreNewItem(
            &self,
            _: u32,
            _: Ref<'_, IShellItem>,
            _: &PCWSTR,
        ) -> windows::core::Result<()> {
            Err(E_ABORT.into())
        }
        fn PostNewItem(
            &self,
            _: u32,
            _: Ref<'_, IShellItem>,
            _: &PCWSTR,
            _: &PCWSTR,
            _: u32,
            _: HRESULT,
            _: Ref<'_, IShellItem>,
        ) -> windows::core::Result<()> {
            Ok(())
        }
        fn UpdateProgress(&self, _: u32, _: u32) -> windows::core::Result<()> {
            Ok(())
        }
        fn ResetTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
        fn PauseTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
        fn ResumeTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
    }
    pub fn send(path: &Path) -> anyhow::Result<()> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            struct Com;
            impl Drop for Com {
                fn drop(&mut self) {
                    unsafe { CoUninitialize() }
                }
            }
            let _com = Com;
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
            op.SetOperationFlags(
                FOFX_RECYCLEONDELETE
                    | FOF_NOERRORUI
                    | FOF_NOCONFIRMATION
                    | FOF_SILENT
                    | FOFX_EARLYFAILURE,
            )?;
            // The Shell parsing API expects a display path, not Rust's verbatim
            // canonical prefix. File I/O still uses the validated canonical path.
            let display = super::super::display_path(path);
            let item: IShellItem =
                SHCreateItemFromParsingName(&HSTRING::from(display.as_os_str()), None)
                    .context("建立回收筒 Shell 項目")?;
            let result = Arc::new(Mutex::new(None));
            let sink: IFileOperationProgressSink = Sink {
                result: result.clone(),
            }
            .into();
            op.DeleteItem(&item, &sink)?;
            op.PerformOperations().context("執行僅回收操作")?;
            anyhow::ensure!(
                !op.GetAnyOperationsAborted()?.as_bool() && *result.lock().unwrap() == Some(true),
                "未完成回收；無法回收時不會永久刪除"
            );
            anyhow::ensure!(!path.exists(), "回收未完成，原位置仍存在");
        }
        Ok(())
    }
}
pub fn recycle(path: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        recycle::send(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        anyhow::bail!("資源回收筒僅支援 Windows")
    }
}
