# 任務清單

已歸檔任務的查詢方式請參考 [歷史任務索引](tasks/README.md)。

## 歸檔資源更名與遊戲瀏覽驗收並升版 0.4.0

- 狀態：`[DONE]`
- 執行日期：2026-12-18
- 完成日期：2026-12-18
- 範圍與文件：將五項已完成工項移至 docs/tasks 的分類歸檔與月份索引，更新 docs/TASKS.md、Cargo.toml、Cargo.lock，將 wotr-portrait-manager 從 0.3.0 升至 0.4.0。提交與推送結果於對話回報。
- 驗證責任與通過條件：使用者已於 2026-12-18 確認功能驗收完成。此工項由 Agent 核對紀錄、日期、連結、重複項目與版號，執行格式檢查、Clippy、完整測試及 Release 編譯，無須另行驗收。
- 歸檔結果：已核對五筆結構化摘要、執行與完成日期、三筆使用者驗收紀錄、月份索引及相對連結，無重複。原工項已移出清單，本次歸檔工項留待下次明確要求歸檔。
- 升版結果：Cargo.toml、Cargo.lock 與 Cargo metadata 的專案版號均為 0.4.0，相依套件版本未變。`cargo fmt --check`、`cargo clippy --all-targets --locked --offline -- -D warnings`、`cargo test --locked --offline --quiet`（69 項通過）、`pwsh -File .\build.ps1 -Offline` 均通過。預設略過的 Windows Shell 測試於功能驗收階段已另行通過，本次升版未重跑。
- 尚待驗證與阻塞：無。
