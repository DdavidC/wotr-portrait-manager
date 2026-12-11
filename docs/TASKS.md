# 任務清單

已歸檔任務的查詢方式請參考 [歷史任務索引](tasks/README.md)。

## 歸檔來源管理驗收並升版 0.2.0

- 狀態：`[DONE]`
- 執行日期：2026-12-11
- 完成日期：2026-12-11
- 最小範圍：記錄使用者已驗收來源管理功能，歸檔既有五項已完成工項；將 package minor 版號由 0.1.0 升至 0.2.0。本檔案變更 slice 完成後，依使用者授權 commit 並 push，Git 結果於對話回報。
- 主要文件：TASKS、歷史 archives／logs／索引、Cargo.toml、Cargo.lock。
- 驗收方式：核對歸檔內容、日期與連結；執行格式、Clippy、測試及 Release 編譯，確認 Cargo.toml 與 Cargo.lock 版本一致。
- 驗證責任：Agent 驗證即可；使用者已於 2026-12-11 明確回報前一階段「已經驗收」，本次無新增 UI 行為。
- 實際結果：五項工項已歸檔至來源管理及工作流程歷史；核對日期、內容、五筆月份索引、無重複項目及有效相對連結後，從 TASKS 移除原紀錄。本次歸檔操作留在 TASKS，不納入本批歸檔。
- 版本與檢查：Cargo.toml、Cargo.lock 的 package 版本均為 0.2.0；`cargo check --offline`、`cargo fmt --check`、`cargo clippy --all-targets --locked --offline -- -D warnings`、`cargo test --locked --offline`（43 項）、`pwsh -File .\build.ps1 -Offline` 全部通過；Release 產物為 `target/release/wotr-portrait-manager.exe`。
- 尚待驗證與阻塞：無；不需要新增使用者操作驗證。後續依已授權指示提交並推送。
