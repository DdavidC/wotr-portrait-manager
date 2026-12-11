# 來源管理歷史

## 來源管理 1：規格與操作預覽

- 執行、完成及歸檔日期：2026-12-11。
- 完成內容：記錄已確認規格與架構，實作目錄列舉、內容快照、操作邊界、父子選取合併及同名衝突預覽。
- 主要文件：`docs/SPEC.md`、`docs/ARCHITECTURE.md`、`src/source_ops.rs`、`tests/source_ops.rs`。
- 決策：肖像組以整個資料夾操作；保護來源根目錄、巢狀來源與程式內部區域；衝突預設略過，可重新命名或加編號，不合併或覆寫。
- 驗證責任與結果：Agent；初次 `cargo test --test source_ops --locked --offline` 5 項通過，涵蓋父子合併、根目錄／內部區域、同名及外部變更。
- 完成時待驗證與阻塞：無。

## 來源管理 2：執行與恢復

- 執行、完成及歸檔日期：2026-12-11。
- 完成內容：Windows 回收筒、同／跨磁碟搬移、持久化逐項紀錄、取消、搬移復原及中斷恢復。
- 主要文件：`src/source_ops/journal.rs`、`src/source_ops/platform.rs`、`tests/source_ops.rs`、`examples/source_smoke.rs`。
- 決策：回收失敗不永久刪除；跨磁碟先暫存複製並核對，再發布與清理；失敗停止後續項目，歧義狀態保留資料；來源管理與遊戲部署紀錄分離。
- 驗證責任與結果：Agent；來源管理測試從 14 項擴增至 23 項並全部通過，涵蓋失敗、取消、外部變更、重啟及來源註冊變動。最終程式碼的 `source_smoke` 在 C: 一般暫存與 E: 專用測試目錄完成真實跨磁碟搬移、復原、回收筒與狀態同步；沙箱無法回收時正確拒絕永久刪除。
- 完成時待驗證與阻塞：無；僅使用合成素材，未修改真實來源及遊戲資料。

## 來源管理 3：圖庫整合

- 執行、完成及歸檔日期：2026-12-11。
- 完成內容：按需載入目錄樹、子目錄建立、多選、拖放、右鍵及工具列操作、確認預覽、來源紀錄、角色配對與部署清單同步、新舊裁切原圖路徑相容。
- 主要文件：`src/ui.rs`、`src/ui/source_manager.rs`、`src/imaging.rs`、`src/scan.rs`、來源管理模組及測試。
- 決策：切換目錄或篩選清除選取；搬移不改遊戲既有圖片；新成果使用組內相對原圖路徑，舊成果優先辨識組內原圖；保留深色介面。
- Agent 驗證：相關自動測試通過，隔離 UI 畫面與可及性樹正常。桌面自動化點擊受 `foreground window did not report a process id` 限制，實際拖放交由使用者確認。
- 使用者確認：2026-12-11 明確回報「已經驗收」，實際操作及 UI 便利性驗收通過。
- 完成時待驗證與阻塞：無。

## 來源管理 4：文件與使用者驗收

- 執行、完成及歸檔日期：2026-12-11。
- 完成內容：README 操作、實際檔案變更與復原說明，以及隔離來源管理驗收步驟與 fixture。
- 主要文件：`README.md`、`docs/TASKS.md`、`examples/smoke_fixture.rs`、`examples/source_smoke.rs`。
- Agent 驗證：核心 19 項、來源管理 23 項、UI 選取 1 項，共 43 項測試通過；`cargo fmt --check`、`cargo clippy --all-targets --locked --offline -- -D warnings`、`pwsh -File .\build.ps1 -Offline` 及 Git 格式檢查通過。Release 產物為 `target/release/wotr-portrait-manager.exe`；真實跨 C:／E: 搬移、復原及回收筒測試成功。
- 使用者確認：2026-12-11 明確回報「已經驗收」，來源管理及 UI 必要驗收完成，包括先前因桌面自動化限制而保留的操作驗收。
- 完成時待驗證與阻塞：無；使用者另要求歸檔、minor 升版、commit 與 push，另列發布工項。
