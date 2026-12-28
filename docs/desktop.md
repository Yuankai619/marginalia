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

### 還沒存檔的內容

- 筆記和講義的草稿存在同一個資料夾的 `drafts/`，每份一個檔案，存檔或捨棄後就刪掉。規則和網頁版相同，見
  [`architecture.md`](architecture.md) 的 Unsaved text：`src/drafts.rs` 是規則和儲存，`src/drafting.rs` 接上編輯器、存檔和詢問，
  頁面只實作它的 `Page`。測試沿用網頁版 `drafts.test.mjs` 的名稱。
- 助教的對話編號、輸入中的草稿和還沒收到完整回答的問題存在 `desktop.json`，按課程資料夾和課程的 `uid` 分開。未完成的問題會保留原頁碼與選取內容，重開後要按「再問一次」才會重送。
- 作答草稿和計時存在 `desktop.json`。交卷成功後只清掉送出的那一份：等待期間又改過的答案留著，當作下一次作答；失敗時全部保留。
- 草稿、作答和上次讀到的頁都以「課程資料夾＋課程或考試的 `uid`」命名，複製出來的資料夾有同一門課也不會混在一起。頁面在載入
  課程時就決定這個名稱，之後一直用同一個，後端重新啟動也不變。沒有 `uid` 就不保留，並告訴使用者。
- 換資料夾時，舊資料夾的請求和頁面都作廢。

## 組成

```
apps/desktop/                GPUI 介面
  src/session.rs             後端連線、進行中的工作（更新和關閉前會先問它）
  src/pages/                 課程、閱讀、考前複習、設定（也是第一次開啟的頁面）
  src/pages/recording/       錄製、復原、說話者、聲紋庫
  src/player.rs              錄影播放器、全螢幕與子母畫面
  src/export.rs              匯出唯讀網站
  src/updates.rs             更新的時機與說明
  src/drafts.rs              還沒存檔的文字：規則與儲存
  release/                   打包、圖示以外的安裝檔案、更新清單
crates/marginalia-backend/   尋找工具、啟動與關閉 Python 後端
crates/marginalia-capture/   原生影音擷取、混音、編碼與本機分段佇列
crates/marginalia-client/    HTTP API 與 SSE 的型別與呼叫
crates/marginalia-core/      跟畫面無關的規則：筆記格式、檢查意見、批改、時間、字串
crates/marginalia-media/     用 ffmpeg 解碼播放影音
crates/marginalia-update/    檢查、下載、驗證、切換版本與復原；另有獨立程式 marginalia-updater
vendor/                      修補過的第三方套件，各自的 README 寫明來源、改動與怎麼換回上游
```

Rust 版本鎖在 `rust-toolchain.toml`，GPUI 與元件庫用 `=` 鎖定版本，`Cargo.lock` 進版控。

## 本機後端

應用啟動 `python -P -m marginalia desktop`。工作目錄是 Python 直譯器所在的資料夾，課程資料夾只從環境變數傳入：上傳的檔案
就算取名 `marginalia.py`，也不會被當成程式執行。後端呼叫 LibreOffice、Poppler、FFmpeg、Claude 和 Codex 時同樣只用完整路徑，
不在課程資料夾裡執行（`server/marginalia/programs.py`，網頁版也一樣）。

1. 應用產生 256 位元的隨機權杖，從 **stdin** 交給後端。權杖不放在命令列或環境變數，其他程式看不到。
2. 後端自己綁定 `127.0.0.1`，連接埠由系統分配，開始接受要求後在 stdout 印出一行
   `{"port": …, "ffmpeg": …}`。
3. 之後每個 HTTP 要求（包含 `/files`、`/docs` 和不存在的路徑）都要有 `Authorization: Bearer <權杖>`，否則在讀取
   內容之前就回 401。後端不允許任何瀏覽器來源，Host 檢查也保留，所以網頁和同一台電腦上的其他程式都碰不到它。
4. stdin 一關閉，後端就結束，並一起結束它啟動的 soffice、ffmpeg 和模型 CLI；工作做到一半最多等 5 秒。應用當掉時 stdin 也會關閉，不會留下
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

課程頁的「匯出網站」先列出會公開的內容，使用者確認後才開始製作，完成後存成一個 ZIP，不覆蓋任何現有檔案。確認之後課程又有
變動，就要重新確認。規則和網頁版相同，見 [`architecture.md`](architecture.md) 的 Confirmed export。

閱讀器是打包時先建好的網頁版，由環境變數 `MARGINALIA_STATIC_DIST` 告訴後端位置；基底路徑先放占位字串，匯出時換成使用者填的
路徑。後端只複製 `files.json` 列出的檔案，資料夾裡多出來的東西不會進 ZIP。

## 更新

啟動後 10 秒檢查一次，之後每 6 小時一次，也可以在設定裡手動檢查。

1. 下載 `releases/latest/download/marginalia-update.json` 和它的 minisign 簽章（Ed25519）。簽章要符合編譯時放進
   應用的公鑰，才會讀取內容。版本沒有比較新就停在這裡，所以重放舊的清單不能讓應用降版。
2. 使用者按下更新後，在版本資料夾裡新建一個只有自己能讀寫的資料夾，把這個系統的壓縮檔下載進去。壓縮檔沒有檔名，
   別的程式沒有路徑可以打開；核對大小和 SHA-256 之後，從同一個檔案代號解壓。符號連結只能指向新版本裡面。
   解壓的同時記下每個檔案的路徑和雜湊（`files.json`），寫好之後才試跑新程式的 `--version`。試跑期間或之後多出來、
   被改過的檔案都不算這個版本的。
3. 應用請後端確認沒有進行中的工作，並從那一刻起不接新工作（`POST /api/desktop/pause`）。還有錄製、匯入、產生筆記、匯出、
   助教回答或批改時就不更新，等使用者之後再按。錄製只要還沒結束或捨棄就算進行中，即使已經很久沒有收到分段：裝置可能只是
   離線，隨時會接著送。介面會列出這些錄製，由使用者決定儲存或捨棄。
4. `marginalia-updater` 等應用結束後啟動新版。新版要在 150 秒內開好視窗、連上後端，並回報這一次更新的隨機代號，
   才把它設成使用中的版本。沒有回報就重新開啟舊版，介面會說明更新沒有成功。

### 版本放在哪裡

使用者安裝的那一份永遠不會被更新改動。每個下載的版本各有一個資料夾，`state.json` 記錄使用中的是哪一個：

| Linux | macOS | Windows |
| --- | --- | --- |
| `~/.local/opt/marginalia-versions` | `~/Library/Application Support/Marginalia Versions` | `%LOCALAPPDATA%\MarginaliaApp` |

- 更新就是新增一個資料夾，再把 `state.json` 換掉。換檔案是一次完成的操作，所以不論更新程式在哪一步中斷，使用中的都是
  完整的舊版或完整的新版。
- 開啟安裝的那一份時，它先看有沒有比自己新的使用中版本，有就改開那一個，打不開就用自己。下載的版本全部壞掉或被刪掉，
  應用仍然能用。使用者自己裝了更新的版本時，用的是新裝的。
  `marginalia --installed` 直接開啟安裝的那一份。
- **更新程式不會自動刪除任何版本。** 設定頁列出下載過的版本和大小，由使用者自己移除。使用中的、可以回復的、正在執行或等著
  更新的都不能移除。下載失敗時的清理和使用者移除走同一個做法：只刪 `files.json` 列出而且雜湊相符的檔案，其餘留著並說明
  是哪一個。中途被結束的下載沒有這份清單，所以什麼都不刪，在設定頁列成未完成的下載，附上資料夾位置。
- 比目前能用的版本舊或一樣新的，不論由哪一份應用發起都不會安裝。「目前能用的」是使用中的那一個，它的程式不見了就是前一個；
  下載、切換和啟動都用這個規則。切換時保留原本的版本作為回復用。
- 每次啟動前先記下一筆，視窗開好並連上後端才清掉。負責開啟的那一份會等到新開的那一份就緒才結束，期間一直占著版本的鎖，所以
  連點好幾次不會被當成好幾次失敗。連續兩次沒有開成，就把那個版本標成不能用，改開前一個能用的，並告訴使用者。每個版本最多
  被放棄一次，全部放棄後用安裝的那一份，不會在壞掉的版本之間來回。
- 無法取得版本鎖或寫入啟動紀錄時，這次直接用安裝的那一份並說明原因。取得版本鎖後才計入啟動次數。
- 課程資料夾不能放在版本資料夾或安裝的資料夾裡面，選擇時就會拒絕。設定檔已經指到裡面時，課程照常能開，只是不能更新，
  介面會請使用者自己把資料夾移到別的地方，再重新選擇。
- 版本資料夾和課程或設定的資料夾互相重疊、或其他使用者可以寫入時，不更新。會檢查版本資料夾本身與各層上層資料夾的權限和存取控制清單。
  Linux 和 macOS 也會檢查符號連結所在的資料夾。使用者自己的群組可以寫入時，群組裡不能有別人。Linux 只看這台電腦的
  `/etc/passwd` 和 `/etc/group`，看不到目錄服務（例如 LDAP）另外加進群組的帳號；系統管理員一律能改動，不在防範範圍。

三個系統用同一個做法，因為有些替換在部分系統做不到：macOS 會阻擋應用改動 `/Applications` 裡的
`.app`，也可能需要管理員權限；Windows 不能替換執行中的檔案，重新命名資料夾也不是一次完成。新增資料夾和換一個小檔案在三個系統都可行。
代價是 Dock 或工作列上釘選的是安裝的那一份，開啟時會多一次啟動；舊版本會佔用磁碟，直到使用者移除。

下載中斷、檔案損壞或簽章不符，都只會顯示原因，原本的版本照常使用。

沒有設定 `MARGINALIA_UPDATE_KEY` 就編譯的版本（包括開發版）不檢查更新。

### Linux 的安裝與移除

`install.sh` 只負責呼叫 `marginalia-updater`，做事的是 `crates/marginalia-update/src/setup.rs`。安裝、更新和移除守同一條規則：
**只動清單上、而且內容沒有改過的檔案**。

- 打包時把每個檔案的雜湊寫進 `files.json`。安裝只複製清單上的檔案，核對完整之後才換掉舊的；選單項目和圖示另外記在
  `outside.json`。
- 安裝的資料夾裡有不認得或改過的檔案時，不安裝新的，並說明是哪一個。沒有清單的舊資料夾也一樣，請先自己移開。
- `install.sh --remove` 刪掉安裝的檔案，以及 `state.json` 記錄的下載版本。兩邊不認得或改過的檔案都會留下並
  列出來，沒有下載完的版本整個留著。課程、設定和草稿不會動。
- 應用還開著時，安裝和移除都會停下來。

### 用本機來源測試更新

`apps/desktop/scripts/release-server.py` 把一個打包好的檔案當成 release 提供，用臨時金鑰簽章，並可以模擬檔案損毀、
簽章不符和下載中斷。用法在檔案開頭。`crates/marginalia-update` 的測試也涵蓋這些情況。
`tests/switch.rs` 在三個系統上用真的 `marginalia-updater` 測試切換：新版正常、當掉、沒有回應、回報錯的代號、第一次正常之後
卻打不開、啟動紀錄寫不進去（唯讀和磁碟滿）、很慢的版本連點好幾次、從舊的版本發起，以及更新程式中途
被結束。其中一項連續更新五次，每次都核對各處的使用者檔案。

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
| `MARGINALIA_OPEN` | 直接開啟某一頁：`os-demo`、`os-demo/ch5/3`、`os-demo/exam/midterm/quiz`、`recording`、`settings` |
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

- 手動執行：建置三個系統的檔案並存成 artifact。不論選分支或標籤，都不簽更新清單，也不發佈。
- 推送 `vX.Y.Z` 標籤（要跟 `Cargo.toml` 的版本相同）：另外簽署更新清單，建立**草稿** release。有人把草稿發佈成
  latest 之後，使用者的應用才會看到更新。

| 系統 | 使用者下載 | 更新用 |
| --- | --- | --- |
| Linux x86_64（glibc 2.35 以上） | `marginalia-desktop-linux-x86_64.tar.gz`，解開後執行 `install.sh`，或直接開啟裡面的 `marginalia` | 同一個檔案 |
| macOS 14 以上，Apple 晶片 | `marginalia-desktop-macos-aarch64.zip` | `.tar.gz` |
| Windows 10 以上，64 位元 | `marginalia-desktop-windows-x86_64.zip` | `.tar.gz` |

打包後，每個系統都用包裡的 Python 和後端處理一段當場合成的對話，走過 FFmpeg、最小的 Whisper 模型和說話者分離
（`apps/desktop/release/try_recording.py`）。沒有通過就不會建立草稿。對話由 `speech.py` 用 Piper 的
[Kristin](https://huggingface.co/rhasspy/piper-voices/blob/6992629d6fdfcf57cbf19cae34e747a532a390f6/en/en_US/kristin/medium/MODEL_CARD)
和 [Norman](https://huggingface.co/rhasspy/piper-voices/blob/6992629d6fdfcf57cbf19cae34e747a532a390f6/en/en_US/norman/medium/MODEL_CARD)
合成，兩個聲音都用公眾領域的 LibriVox 錄音從頭訓練。

Windows 版附上 Microsoft C++ 執行檔，剛裝好的 Windows 也能開。編譯好的程式會放進快取，只改打包時不必重新編譯；標籤一律重新編譯。

沒有 Intel Mac 版：語音辨識用的 onnxruntime 已不提供該平台的套件。

### 發佈前要準備的金鑰與憑證

這些都要由擁有者產生，不要進版控。`MARGINALIA_UPDATE_SECRET_KEY` 放在 GitHub 的 `release` environment；其他的放在
repository 層級的 variables 和 secrets，因為建置的工作不在那個 environment 裡，讀不到放在裡面的值。

| 名稱 | 種類 | 用途 | 沒有的話 |
| --- | --- | --- | --- |
| `MARGINALIA_UPDATE_KEY` | variable | 更新用的 minisign 公鑰（`.pub` 的第二行） | 標籤建置會停止；手動建置的版本不檢查更新 |
| `MARGINALIA_UPDATE_SECRET_KEY` | secret | 對應的私鑰，用 `minisign -G -W` 產生。**要另外離線備份**：遺失後，已安裝的應用就無法再自動更新 | 不能建立 release |
| `MACOS_CERTIFICATE`、`MACOS_CERTIFICATE_PASSWORD`、`MACOS_SIGN_IDENTITY` | secret | Apple Developer ID Application 憑證（base64 的 .p12）、密碼、憑證名稱 | 只做 ad hoc 簽章，使用者要到系統設定允許開啟 |
| `APPLE_ID`、`APPLE_APP_PASSWORD`、`APPLE_TEAM_ID` | secret | 公證 | 有憑證時這一步會失敗 |
| `WINDOWS_CERTIFICATE`、`WINDOWS_CERTIFICATE_PASSWORD` | secret | 程式碼簽章憑證（base64 的 .pfx） | SmartScreen 會警告 |

`release` environment 建議設定需要人工核准。這個流程用到的 Actions 都固定在完整的 commit SHA，升級時連同後面的版本註解一起改。

## 錄製與說話者

在課程列表或課程頁開啟「錄製」。從課程頁進來會先選好這門課，也可以改選其他課程，或在開始時自動建立新課程。
請先取得參與者同意，再按「測試音量」。選「畫面與聲音」時，請播放會議聲音並說話，分別確認兩個音量表。
預覽中會顯示選取的畫面。未偵測到共享聲音時，開始前會請你再次確認。
僅共享視窗時，系統聲音仍可能包含其他程式。要避免回音，請戴耳機。

錄音需要有 AAC 編碼器的 FFmpeg，錄影另需 libx264。程式直接向系統擷取，無須開瀏覽器。

| 平台 | 畫面與聲音 | 設定與限制 |
| --- | --- | --- |
| macOS 14 以上 | ScreenCaptureKit 擷取螢幕或視窗及共享聲音，Core Audio 擷取麥克風 | 在「系統設定 → 隱私權與安全性」允許麥克風、螢幕與系統音訊錄製，重新開啟應用。共享聲音範圍由系統決定 |
| Windows | Windows Graphics Capture 擷取螢幕或視窗，WASAPI 擷取預設麥克風與預設輸出 | 在「設定 → 隱私權與安全性」檢查麥克風與螢幕擷取權限。輸出裝置未播放時可能還在等待訊號 |
| Linux Wayland | 透過 xdg-desktop-portal 選取來源，經 PipeWire 讀取 | 需要支援 ScreenCast 的桌面入口及 GStreamer（gst-launch-1.0、pipewiresrc、queue、identity、videoconvert、videoscale）。可否選單一視窗取決於桌面環境 |
| Linux X11 | 可擷取整個桌面或用 XComposite 擷取單一視窗 | 使用 24 或 32 位元色深。跨多台螢幕的根視窗會錄下整個桌面 |

兩種 Linux 桌面都用 PulseAudio 或 PipeWire 的 PulseAudio 相容服務。需安裝 `pulseaudio-utils`（`parec`、`pactl`），
並在系統的音效設定選好麥克風和輸出裝置。Debian 或 Ubuntu 的 Wayland 環境另需 `gstreamer1.0-tools`、
`gstreamer1.0-pipewire` 和 `gstreamer1.0-plugins-base`。

錄製時可以切去看投影片。X11 視窗暫時隱藏或最小化時保留最後一格，還原後繼續擷取。
來源中斷時，視窗標題和錄製頁會提示，其他來源繼續錄製。音訊裝置斷線後每秒嘗試重連一次。所有來源都中斷 5 秒才會自動結束。
Linux 會跟隨預設輸出裝置。插拔耳機或更換輸出時，系統聲音會短暫靜音，錄製頁會顯示正在重新連接。麥克風和畫面會繼續錄製。
錄製期間不能更新或切換課程資料夾。
關閉視窗要先確認，應用會等錄製儲存完才結束。若因此中斷轉錄，請在「錄製紀錄」按「重試」。

應用會把尚未送達的分段與這次錄製的寫入資訊放在應用資料夾的 `recordings-<資料夾識別碼>/`，後端確認收到才移除分段。
每個課程資料夾分開保存。從更新提示按「復原並儲存」也會先補送本機分段。
錄製期間會要求系統暫停閒置睡眠。若系統不允許，請保持電腦喚醒。計時只包含實際錄製的長度。
從睡眠喚醒後，會提示漏錄的時間。音訊緩衝區溢位也會提示。編碼器若沒有回應，會限時結束並儲存已完成的分段。
本機寫入佇列已滿時，錄製頁會提示正在等候磁碟寫入。等滿 30 秒會停止錄製，視窗標題會立即顯示已停止。
請讓應用程式保持開啟，待磁碟恢復後儲存已保留的完整分段。
當機或休眠後若錄製中斷，請在原本的裝置開啟同一個課程資料夾，按「復原並儲存」。尚未寫到磁碟的分段可能遺失。
若缺少寫入資訊，要等後端確認沒有新分段才能復原後端已收到的部分。其餘的可以另行匯出，可能缺少檔頭，無法單獨播放。
「捨棄」會永久刪除未完成的錄製。寫入保護與磁碟格式見 [錄製契約](architecture.md#local-recording-and-speakers-v1)。

處理失敗時，若已有原始檔，可以從「錄製紀錄」下載。
在 Linux 上，若選檔服務已啟動但後端出錯，GPUI 會把錯誤當成取消，下載或匯出時可能沒有提示。
「查看結果」可依說話者篩選逐字稿，按時間播放，字幕會顯示說話者姓名。修正姓名或角色只會影響這場錄製。
要儲存聲紋，請先把「說話者 1」之類的預設名稱換成姓名。
每次都需另外取得本人同意並勾選儲存，或明確按下確認建議並儲存，才會新增聲紋樣本。
「復原確認」只移除這次加入的樣本。聲紋庫改名、合併或移除樣本不會自動改寫其他場次的姓名。
