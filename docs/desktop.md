# 桌面版

`apps/desktop` 是用 Rust 和 [GPUI](https://gpui.rs) 畫的獨立應用，功能以網頁版為準，逐項對照見
[desktop-parity.md](desktop-parity.md)。介面是原生繪製，沒有 WebView；課程處理沿用 `server/` 的 Python 後端，
由應用自己啟動和關閉。

## 資料留在哪裡、送到哪裡

- 教材、錄影、逐字稿、筆記、對話和作答紀錄都在使用者電腦的課程資料夾，應用不會上傳到 Marginalia 的伺服器
  （沒有這種伺服器）。
- **產生筆記、筆記檢查、考前複習和助教會把相關內容送到使用者登入的 Claude 或 Codex**：投影片圖片與文字、逐字稿、
  筆記和提問。這些功能需要網路，費用算在使用者自己的方案。
- 語音轉文字在本機執行。第一次使用時會從 Hugging Face 下載語音模型。
- 檢查更新時會連到 GitHub Releases，只下載檔案，不帶任何課程或使用者資料。可以在設定裡關掉。

所以不要把桌面版寫成「完全離線」。

| | Linux | macOS | Windows |
| --- | --- | --- | --- |
| 課程（預設）、設定、紀錄檔 | `~/.local/share/marginalia` | `~/Library/Application Support/Marginalia` | `%LOCALAPPDATA%\Marginalia` |

課程資料夾可以在設定裡換。程式本身不寫入安裝資料夾，更新或移除程式都不會動到這些資料。

## 組成

```
apps/desktop/                GPUI 介面
  src/session.rs             後端連線、進行中的工作（更新和關閉前會先問它）
  src/pages/                 課程、閱讀、考前複習、設定（也是第一次開啟的頁面）
  src/player.rs              錄影播放器
  src/export.rs              匯出唯讀網站
  src/updates.rs             更新的時機與說明
  release/                   打包、圖示以外的安裝檔案、更新清單
crates/marginalia-backend/   尋找工具、啟動與關閉 Python 後端
crates/marginalia-client/    HTTP API 與 SSE 的型別與呼叫
crates/marginalia-core/      跟畫面無關的規則：筆記格式、檢查意見、批改、時間、字串
crates/marginalia-media/     用 ffmpeg 解碼播放影音
crates/marginalia-update/    檢查、下載、驗證、替換與復原；另有獨立程式 marginalia-updater
```

Rust 版本鎖在 `rust-toolchain.toml`，GPUI 與元件庫用 `=` 鎖定版本，`Cargo.lock` 進版控。

## 本機後端

應用啟動 `python -m marginalia desktop`：

1. 應用產生 256 位元的隨機權杖，從 **stdin** 交給後端。權杖不放在命令列或環境變數，其他程式看不到。
2. 後端自己綁定 `127.0.0.1`，連接埠由系統分配，開始接受要求後在 stdout 印出一行
   `{"port": …, "ffmpeg": …}`。
3. 之後每個 HTTP 要求（包含 `/files`、`/docs` 和不存在的路徑）都要有 `Authorization: Bearer <權杖>`，否則在讀取
   內容之前就回 401。後端不允許任何瀏覽器來源，Host 檢查也保留，所以網頁和同一台電腦上的其他程式都碰不到它。
4. stdin 一關閉，後端就結束，並一起結束它啟動的 soffice、ffmpeg 和模型 CLI。應用當掉時 stdin 也會關閉，不會留下
   沒人管的後端。Windows 另外用 Job Object 保證。

後端意外停止時，介面會顯示原因並可以重新啟動。同一份資料一次只能開一個應用（`desktop.lock`）。

限制：同一個使用者帳號下、能讀取其他行程記憶體的程式不在防護範圍，那種程式本來就能直接讀課程檔案。

`pnpm dev` 的網頁模式沒有改變，不需要權杖。

## 需要的程式

LibreOffice（只有 pptx 需要）、Poppler、FFmpeg 和 Claude Code 由使用者安裝，應用在第一次開啟時檢查，缺少的附上該
系統的安裝指令和官方網站；缺了也能先用其他功能。從圖形介面開啟的程式常拿不到終端機的 `PATH`，所以應用也會找
Homebrew、`~/.local/bin`、LibreOffice 的安裝位置等常見路徑。

安裝檔不含 Claude Code 的執行檔，也不含 imageio-ffmpeg 附的 GPL 版 FFmpeg。

## 匯出

課程頁的「匯出網站」會建立一個新資料夾，不覆蓋任何現有檔案。閱讀器是打包時先建好的網頁版（基底路徑先放占位字串，
匯出時換成使用者填的路徑），內容由 `python -m marginalia export <course> --out <folder>` 寫入，範圍跟
[`architecture.md`](architecture.md) 的 Static export 相同。

## 更新

啟動後 10 秒檢查一次，之後每 6 小時一次，也可以在設定裡手動檢查。

1. 下載 `releases/latest/download/marginalia-update.json` 和它的 minisign 簽章（Ed25519）。簽章要符合編譯時放進
   應用的公鑰，才會讀取內容。版本沒有比較新就停在這裡，所以重放舊的清單不能讓應用降版。
2. 使用者按下更新後，下載這個系統的壓縮檔，核對清單裡的大小和 SHA-256，解壓到安裝資料夾旁邊，並試跑新程式的
   `--version`。到這一步都沒有動到現有安裝。
3. 沒有進行中的工作、也沒有沒存的內容時才重新啟動；產生筆記、匯入、匯出、助教回答或批改進行中，就等使用者之後自己按。
4. `marginalia-updater` 等應用結束後交換新舊資料夾（Linux 和 macOS 是一次完成的原子操作），啟動新版。新版要在
   150 秒內開好視窗並連上後端，才會刪掉舊版；沒有回報就換回舊版並重新開啟，介面會說明更新沒有成功。

下載中斷、檔案損壞或簽章不符，都只會顯示原因，原本的版本照常使用。

沒有設定 `MARGINALIA_UPDATE_KEY` 就編譯的版本（包括開發版）不檢查更新。

### 用本機來源測試更新

`apps/desktop/scripts/release-server.py` 把一個打包好的檔案當成 release 提供，用臨時金鑰簽章，並可以模擬檔案損毀、
簽章不符和下載中斷。用法在檔案開頭。`crates/marginalia-update` 的測試也涵蓋這些情況，以及新版無法啟動時的復原。

## 開發

```
uv sync --directory server
pnpm install && node apps/desktop/scripts/build-reader.mjs     # 匯出才需要
cargo run -p marginalia-desktop
```

Linux 編譯需要的套件見 `.github/workflows/ci.yml` 的 desktop 工作。Debug 版使用 `server/.venv` 和這個 repo 的閱讀器。

| 環境變數 | 用途 |
| --- | --- |
| `MARGINALIA_DESKTOP_DATA` | 換掉放設定與紀錄檔的資料夾 |
| `MARGINALIA_COURSES` | 換掉課程資料夾 |
| `MARGINALIA_OPEN` | 直接開啟某一頁：`os-demo`、`os-demo/ch5/3`、`os-demo/exam/midterm/quiz`、`settings` |
| `MARGINALIA_LOG` | 紀錄等級，例如 `debug` |
| `MARGINALIA_UPDATE_URL` | 換掉更新來源；簽章還是要符合 |

`apps/desktop/scripts/fixture.py <folder>` 產生合成課程，截圖和手動測試都用它，不要用真實教材。

提交前：

```
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

## 發佈

`.github/workflows/desktop-release.yml`：

- 手動執行：建置三個系統的檔案並存成 artifact，不發佈。
- 推送 `vX.Y.Z` 標籤（要跟 `Cargo.toml` 的版本相同）：另外簽署更新清單，建立**草稿** release。有人把草稿發佈成
  latest 之後，使用者的應用才會看到更新。

| 系統 | 使用者下載 | 更新用 |
| --- | --- | --- |
| Linux x86_64（glibc 2.35 以上） | `marginalia-desktop-linux-x86_64.tar.gz`，解開後執行 `install.sh`，或直接開啟裡面的 `marginalia` | 同一個檔案 |
| macOS 14 以上，Apple 晶片 | `marginalia-desktop-macos-aarch64.zip` | `.tar.gz` |
| Windows 10 以上，64 位元 | `marginalia-desktop-windows-x86_64.zip` | `.tar.gz` |

沒有 Intel Mac 版：語音辨識用的 onnxruntime 已不提供該平台的套件。

### 發佈前要準備的金鑰與憑證

這些都要由擁有者產生，放進 GitHub 的 `release` environment 或 repository secrets，不要進版控。

| 名稱 | 種類 | 用途 | 沒有的話 |
| --- | --- | --- | --- |
| `MARGINALIA_UPDATE_KEY` | variable | 更新用的 minisign 公鑰（`.pub` 的第二行） | 標籤建置會停止；手動建置的版本不檢查更新 |
| `MARGINALIA_UPDATE_SECRET_KEY` | secret | 對應的私鑰，用 `minisign -G -W` 產生。**要另外離線備份**：遺失後，已安裝的應用就無法再自動更新 | 不能建立 release |
| `MACOS_CERTIFICATE`、`MACOS_CERTIFICATE_PASSWORD`、`MACOS_SIGN_IDENTITY` | secret | Apple Developer ID Application 憑證（base64 的 .p12）、密碼、憑證名稱 | 只做 ad hoc 簽章，使用者要到系統設定允許開啟 |
| `APPLE_ID`、`APPLE_APP_PASSWORD`、`APPLE_TEAM_ID` | secret | 公證 | 有憑證時這一步會失敗 |
| `WINDOWS_CERTIFICATE`、`WINDOWS_CERTIFICATE_PASSWORD` | secret | 程式碼簽章憑證（base64 的 .pfx） | SmartScreen 會警告 |

`release` environment 建議設定需要人工核准。

## 之後要加的錄音

後端已經支援錄音、同步錄影和說話者辨識，契約在 [architecture.md](architecture.md) 的
「Local recording and speakers (v1)」。桌面版的畫面還沒做，位置先留好：

- 擷取麥克風、系統聲音和螢幕放在新的 `crates/marginalia-capture`，由應用直接擷取，混成一條音軌後編成一個連續的
  WebM、MP4 或 WAV。`marginalia-media` 只負責播放。
- 上傳走 `crates/marginalia-client`：建立錄製、依序上傳分段、結束。每次錄製產生一個 128 位元的隨機值，
  建立、上傳、結束和捨棄都帶 `X-Recording-Writer`。這個值只存在復原佇列裡，不寫進網址、錯誤訊息或 log。
- 還沒送達的分段和 `X-Recording-Writer` 的值先寫進應用的資料夾，後端確認收到才刪。應用或後端中途結束，下次開啟可以接著送。
- 不直接寫進課程的 `materials/`。後端處理完才把成品放進去，之後的對齊和產生筆記跟其他錄影一樣。
- 錄音時持有 `session.rs` 的 `Working`。關閉視窗、換課程資料夾和安裝更新都已經先檢查它，錄音中不會被打斷。
  後端處理錄音的工作（`recording`）和其他工作一樣，也會擋住這三件事。
- macOS 需要在 `Info.plist` 加上麥克風與螢幕錄製的用途說明，並在 `entitlements.plist` 加上音訊輸入權限。
