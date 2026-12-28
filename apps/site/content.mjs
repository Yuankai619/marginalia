export const platforms = [
  {
    name: "Linux",
    file: "marginalia-desktop-linux-x86_64.tar.gz",
    "zh-TW": [
      "Ubuntu 22.04 以上，x86_64",
      "解壓縮後執行 <code>./install.sh</code>，或直接開啟資料夾裡的 <code>marginalia</code>。",
    ],
    en: [
      "Ubuntu 22.04 or later, x86_64",
      "Extract the archive and run <code>./install.sh</code> or open <code>marginalia</code> directly.",
    ],
  },
  {
    name: "macOS",
    file: "marginalia-desktop-macos-aarch64.zip",
    "zh-TW": [
      "macOS 14 以上，Apple 晶片",
      "預覽版尚未取得 Apple 簽章，第一次開啟會被擋下，請到「系統設定」的「隱私權與安全性」按「強制打開」。",
    ],
    en: [
      "macOS 14 or later, Apple silicon",
      "When macOS blocks this unsigned app on first launch, go to System Settings → Privacy & Security and click Open Anyway.",
    ],
  },
  {
    name: "Windows",
    file: "marginalia-desktop-windows-x86_64.zip",
    "zh-TW": [
      "Windows 10 以上，64 位元",
      "解壓縮後執行 <code>marginalia.exe</code>，若出現 SmartScreen，請選「其他資訊」再選「仍要執行」。",
    ],
    en: [
      "Windows 10 or later, 64-bit",
      "Unzip and run <code>marginalia.exe</code>, then choose More info → Run anyway if SmartScreen appears.",
    ],
  },
];

export const zh = {
  lang: "zh-TW",
  locale: "zh_TW",
  name: "繁體中文",
  path: "",
  title: "Marginalia 把上課錄影變成逐頁筆記",
  description:
    "用投影片和課堂錄影整理繁體中文筆記，點時間就能重聽原話。自行安裝，在本機轉錄，用自己的 Claude 訂閱產生筆記。",
  skip: "跳到主要內容",
  theme: "深色模式",
  start: "開始使用",
  download: "下載桌面版",
  preview: "這是 0.1.0 預覽版。macOS 和 Windows 版尚未在實機上完整測試。",
  updates: "這一版不會自動檢查更新，請回到這裡下載新版。",
  privacy:
    "課程和錄影留在你的電腦。產生筆記和使用助教需要自己的 Claude 或 Codex 帳號，相關內容會傳送給你選用的服務。",
  dependencies:
    "首次開啟時，Marginalia 會檢查需要另裝的 FFmpeg、Poppler 和匯入 .pptx 所需的 LibreOffice，並提供安裝指令。要產生筆記或使用助教，請安裝 Claude Code 並登入。若使用 Codex，請安裝 Codex CLI 並登入。",
  headline: "<span>把上課錄影</span><span>變成<mark>逐頁筆記</mark></span>",
  intro:
    "Marginalia 會比對投影片和錄影，把老師的解說整理在每一頁旁邊。讀到想重聽的地方，點一下筆記裡的時間，就能回到那一秒。",
  tour: "切換閱讀器畫面",
  views: {
    reader: {
      title: "逐頁對照",
      text: "翻到月相這一頁，就能對照投影片、繁中筆記和這一段的逐字稿。",
      alt: "月相投影片和本頁筆記。重點以黃色標出，旁邊附有錄影時間。",
    },
    replay: {
      title: "重聽講解",
      text: "想再聽一次手電筒的例子？點筆記裡的 02:16，錄影就從這裡開始播。",
      alt: "點選筆記中的 02:16 後，浮動播放器停在第三堂課的第 2 分 16 秒。",
    },
    editor: {
      title: "動手改寫",
      text: "用 Markdown 補上自己的理解。存檔後，重新產生筆記也會保留你的修改。",
      alt: "月相筆記的 Markdown 編輯器，可以編輯文字、標記重點和插入時間連結。",
    },
  },
  caption: "實際操作截圖。範例使用自製教材、合成逐字稿和手動撰寫的筆記。",
  expand: "放大畫面",
  close: "關閉大圖",
  before: "開始之前",
  facts: [
    [
      "只有投影片也能用嗎？",
      "可以。匯入 PDF 或 PowerPoint 就能整理筆記。有 MP4 課堂錄影時，還能比對畫面、加上時間連結。錄影中沒講到的頁面會註明只根據投影片整理。",
    ],
    [
      "哪些工作在本機完成？",
      "你需要自行安裝 Marginalia。投影片比對和語音轉錄都在本機執行，課程和筆記也存放在本機。首次轉錄會下載 Whisper 模型。轉錄長錄影較耗時，也會占用較多 CPU 資源。",
    ],
    [
      "哪些內容會送出去？",
      "產生筆記會使用你自己的 Claude 訂閱額度，將投影片圖文和逐字稿片段送到 Claude。AI 助教和考前複習會將相關課程內容送到你選用的 Claude 或 Codex。產生模擬考時也會送出已上傳的考古題，請 AI 批改時則會送出該題作答。",
    ],
  ],
  install: "在本機安裝",
  guide: "完整安裝說明",
  copy: "複製指令",
  copied: "已複製",
  selected: "已選取指令",
  tools:
    "從原始碼安裝的網頁版目前支援 Linux 和 macOS，尚不支援直接在 Windows 上執行。準備好 Git、Node.js 22、pnpm 10.17.0、Python 3.12、uv、Poppler 和 FFmpeg。使用 PowerPoint 另需 LibreOffice。安裝 Claude Code 並登入訂閱帳號後，在終端機執行下列指令。",
  first:
    "打開 <code>http://localhost:5173</code>，按「新增課程」，輸入名稱後按「建立課程」。把有權交給 Claude 處理的簡報和錄影拖到課程頁，按「產生筆記」，選好簡報後按「開始」。",
  share: "匯出唯讀課程",
  license: "MIT 授權",
  top: "回到頁首",
};

export const en = {
  lang: "en",
  locale: "en_US",
  name: "English",
  path: "en/",
  title: "Marginalia — Lecture notes, slide by slide",
  description:
    "Turn lecture recordings and slides into Traditional Chinese notes linked to the original video. Install locally and generate notes with your own Claude subscription.",
  skip: "Skip to content",
  theme: "Dark mode",
  start: "Get started",
  download: "Download the desktop app",
  preview:
    "Version 0.1.0 is a preview. We haven’t fully tested the macOS and Windows builds on physical devices.",
  updates:
    "This version doesn’t check for updates. Come back here to download new versions.",
  privacy:
    "Courses and recordings stay on your computer. Generating notes and using the tutor require your own Claude or Codex account. Relevant content goes to the service you choose.",
  dependencies:
    "On first launch, Marginalia checks for FFmpeg, Poppler and LibreOffice (for .pptx imports) and shows how to install them. To generate notes or use the tutor, install Claude Code and sign in. If you use Codex, install the Codex CLI and sign in instead.",
  headline: "Lecture notes, <mark>slide by slide</mark>",
  intro:
    "Marginalia matches your slides to a lecture recording and puts the explanation beside each slide. Click a time in your notes to hear it again.",
  tour: "Choose a reader screenshot",
  views: {
    reader: {
      title: "Read along",
      text: "Read the notes beside each slide. The interface and notes use Traditional Chinese.",
      alt: "A slide on moon phases with highlighted notes and timestamps in Traditional Chinese.",
    },
    replay: {
      title: "Replay",
      text: "Click 02:16 in the notes to replay the flashlight example.",
      alt: "The floating player at 2 minutes 16 seconds in the third lecture, opened from a note.",
    },
    editor: {
      title: "Edit",
      text: "Edit in Markdown. Regenerating notes preserves the changes you save.",
      alt: "The Markdown editor for the moon phases slide, with tools for highlights and time links.",
    },
  },
  caption:
    "Actual screenshots with slides, a transcript and manually written notes created for this demo.",
  expand: "Enlarge",
  close: "Close image",
  before: "Before you start",
  facts: [
    [
      "Can I use slides alone?",
      "Yes. Start with a PDF or PowerPoint deck. Add an MP4 lecture recording to match slides to video and link back to specific moments. If the lecture skips a slide, its notes say they’re based on the slide alone.",
    ],
    [
      "What runs locally?",
      "You install Marginalia on your computer. Slide matching, transcription and file storage are local. The first transcription downloads a Whisper model. Long recordings can take time and use a lot of CPU.",
    ],
    [
      "What gets sent out?",
      "Generating notes uses your own Claude subscription and sends slide images, text and transcript excerpts to Claude. The study assistant and exam prep send course context to your chosen service, Claude or Codex. Quiz generation also sends any past papers you uploaded. AI grading sends the answer you ask it to grade.",
    ],
  ],
  install: "Install locally",
  guide: "Full setup guide",
  copy: "Copy",
  copied: "Copied",
  selected: "Selected",
  tools:
    "The web app installed from source supports Linux and macOS. It doesn’t currently support running directly on Windows. You’ll need Git, Node.js 22, pnpm 10.17.0, Python 3.12, uv, Poppler and FFmpeg. For PowerPoint, add LibreOffice. Install Claude Code, sign in with your subscription, then run these commands in a terminal.",
  first:
    "Open <code>http://localhost:5173</code>, click 新增課程 (New course), enter a name and click 建立課程 (Create course). Drag a deck and a recording you have permission to share with Claude onto the course page. Click 產生筆記 (Generate notes), select the deck and click 開始 (Start).",
  share: "Export a read-only course",
  license: "MIT license",
  top: "Back to top",
};
