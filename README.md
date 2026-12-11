# WotR 肖像工坊

Windows Rust 桌面工具，管理《Pathfinder: Wrath of the Righteous》的本機肖像素材、製作三尺寸圖片，並部署至一般肖像或 CustomNpcPortraits 使用的角色目錄。

## 執行

直接開啟 `target/release/wotr-portrait-manager.exe`。資料預設存於 `%LOCALAPPDATA%\WotrPortraitManager`；不需要網路服務或管理員權限。

1. 在「遊戲路徑設定」確認遊戲安裝目錄，以及使用者資料目錄（`Portraits` 的上一層）。預設使用目前 Windows 使用者的 LocalLow 資料目錄。
2. 按「加入來源目錄」或「加入遊戲 Mods 目錄」。來源可有多層子目錄，移除來源只移除索引。
3. 在圖庫選擇現成肖像組，或開啟 PNG／JPEG／WebP 原圖製作。`Old Version` 等子資料夾會顯示成獨立版本。
4. 選擇用途及精確的遊戲角色名稱，加入部署清單。角色名稱不會自動翻譯；優先從遊戲已產生的目錄選擇。
5. 到「部署清單」確認每組的衝突策略，產生預覽，再按「套用已預覽的變更」。預設衝突時跳過整組，亦可選擇備份後覆寫；一般肖像可直接更名。
6. 「操作紀錄」可以逐次還原最近部署。遇到外部修改時停止還原，保留現況及備份；處理衝突後可按「恢復此未完成操作」重試。

一般肖像的資料夾名稱不得使用 `CustomNpcPortraits - ` 前綴。指定角色時只輸入角色名稱，由工具加入前綴。第一版處理角色根目錄，偵測到指向子版本的 `.current` 標記會停止部署；劇情或變身特殊目錄不會被修改。實際遊戲顯示仍取決於 Mod 狀態、遊戲語言與當前角色狀態。

## 部署規則

以下目錄均相對於設定的遊戲使用者資料目錄：

| 用途 | 目標 | 必要圖片 |
| --- | --- | --- |
| 一般肖像 | `Portraits\自訂名稱` | 三張 |
| 主角、隊友、傭兵 | `Portraits\CustomNpcPortraits - 角色名稱` | 三張 |
| NPC | `Portraits - Npc\角色名稱` | Medium；其他可選 |

三個標準輸出為 `Fulllength.png`（692 × 1024）、`Medium.png`（330 × 432）、`Small.png`（185 × 242）。裁切室可分別選擇三個固定比例裁切框；點擊或拖曳原圖設定中心，再調整放大倍率。預覽下方會提示原圖解析度不足。

製作成果和原圖副本保存在工具圖庫，裁切設定存在該組的 `recipe.json`；「重新編輯，另存新版」可從原圖重新製作。原始素材不會被覆寫。現成組尺寸偏差可在提示後原樣部署；實際格式不是 PNG 時，必須先使用「另存 PNG 格式副本」。格式轉換保留目前尺寸，尺寸調整請使用裁切製作。

NPC 未提供的可選圖片若已存在於目標，將保留並列在預覽中。素材包的 `definition.json`、DLL、Vortex 標記與其他非肖像檔案不會部署。

## 資料與恢復

- `state.json`：版本化設定、來源、索引與角色配對。
- `thumbnails/`：可重建的縮圖快取。
- `library/`：自行製作或轉換的肖像組與原圖副本。
- `history/<操作 ID>/record.json`：部署狀態、前後雜湊與檔案明細；同目錄內保存準備檔和備份。
- `app.lock`：同一資料目錄只允許一個程式執行個體。

部署先準備全部圖片與備份，再以暫存檔替換目標。這不會原地改寫目標的硬連結。來源或目標在預覽後改變時，必須重新預覽；中斷後依雜湊恢復。還原只處理紀錄中的圖片，保留空目錄與其他檔案。備份不會自動清除，請留意磁碟空間。

多檔案部署不是作業系統級的原子交易；執行期間其他程式仍可能看到短暫的新舊混合狀態。建議關閉遊戲後套用，再重新進入遊戲檢查。工具不修改 Mod DLL、`Settings.xml` 或 Vortex 狀態，不提供遊戲內熱更新。

## 手動編譯

先安裝 **PowerShell 7**、**Rust MSVC 工具鏈**，以及 Visual Studio Build Tools 的「使用 C++ 的桌面開發」工作負載（含 Windows SDK）。確認 `cargo` 已加入 PATH。

在專案根目錄執行：

```powershell
pwsh -File .\build.ps1
```

預設編譯 **Release** 版本，使用 `Cargo.lock` 固定的依賴版本。一般輸出位置為 `target\release\wotr-portrait-manager.exe`；腳本完成時會顯示 Cargo 實際產出的完整路徑，也會遵循自訂的 Cargo 輸出目錄設定。

可選參數：

```powershell
# 編譯 Debug 版本，預設輸出至 target\debug
pwsh -File .\build.ps1 -Configuration Debug

# 套件已下載時，使用離線模式編譯 Release
pwsh -File .\build.ps1 -Offline

# 也可合併使用
pwsh -File .\build.ps1 -Configuration Debug -Offline
```

也可以從其他目錄使用腳本的絕對路徑執行；腳本會自動切換到專案目錄，結束時還原原本的工作目錄。首次編譯通常需要連網下載依賴；離線快取不足或編譯失敗時，腳本會顯示錯誤並以非零結束碼結束。腳本只負責編譯，不會自動啟動程式。

## 開發與驗證

使用 Windows MSVC Rust 工具鏈與 PowerShell 7。依賴版本由 `Cargo.lock` 固定；本次驗證環境為 Rust 1.99.1。

```powershell
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --release --locked
```

測試使用暫存目錄及合成圖片，涵蓋來源掃描、格式檢查、裁切輸出、路徑驗證、覆寫／備份、硬連結、外部改動及中斷恢復，不寫入真實遊戲資料。

`WOTR_PM_DATA_DIR` 環境變數可指定獨立的絕對資料目錄，供測試或可攜使用。不要讓兩個資料目錄的程式同時操作同一遊戲目錄。

```powershell
cargo run --example smoke_fixture --locked
$env:WOTR_PM_DATA_DIR = Join-Path (Get-Location) 'target\smoke\app'
cargo run --locked
```

上述 fixture 建立完全隔離的來源與假遊戲資料目錄，適合手動驗證完整 UI 流程。正式使用前移除該環境變數。

## 第一版界線

目前提供一般、指定角色與 NPC 的直接套用及備份還原。尚未包含軍隊／戰術肖像、壓縮包匯入、Mod 安裝、Vortex 整合、多套配置切換、自動角色翻譯或劇情狀態配對。

放置規則參考 [CustomNpcPortraits 作者程式碼](https://github.com/edvin76/CustomNpcPortraits)。本工具與 Owlcat Games、該 Mod 作者及 Vortex 無隸屬關係。
