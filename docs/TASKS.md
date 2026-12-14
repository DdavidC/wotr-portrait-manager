# 任務清單

已歸檔任務的查詢方式請參考 [歷史任務索引](tasks/README.md)。

## 歸檔圖庫操作與圖片檢視驗收並升版 0.3.0

- 狀態：`[DONE]`
- 執行日期：2026-12-14
- 完成日期：2026-12-14
- 最小範圍：歸檔七項已完成工項，將 wotr-portrait-manager 從 0.2.0 升至 0.3.0。完成後依授權提交、推送，在對話回報 Git 結果。
- 主要文件：docs/TASKS.md、歷史索引與歸檔、Cargo.toml、Cargo.lock。
- 驗收方式：檢查歸檔摘要、日期、索引、連結與重複項目，核對套件版本，執行格式檢查、Clippy、測試及 Windows Release 編譯。
- 驗證責任：Agent 驗證即可。使用者已於 2026-12-14 確認圖庫功能驗收完成，本次歸檔與升版沒有新增介面行為。
- 歸檔結果：七項歸檔、月份索引、日期與驗收結果已核對，無重複，20 個相對連結有效。原工項已移出清單，本次歸檔工項留待下次歸檔。
- 升版結果：Cargo.toml 與 Cargo.lock 的套件版號均為 0.3.0。`cargo check --offline`、`cargo fmt --check`、`cargo clippy --all-targets --locked --offline -- -D warnings`、`cargo test --locked --offline --quiet`（53 項通過）、`pwsh -File .\build.ps1 -Offline` 均通過。預設略過的 Windows Shell 測試已於功能驗收階段另行通過，本次升版未重跑。
- 尚待驗證與阻塞：無。
