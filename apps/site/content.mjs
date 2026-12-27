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
  caption: "實際操作畫面，教材為自製的天文學範例。",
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
      "你需要在自己的電腦上安裝 Marginalia。投影片比對和語音轉錄都在本機執行，首次轉錄會下載 Whisper 模型。課程和 Markdown 筆記存在你的電腦上。",
    ],
    [
      "哪些內容會送出去？",
      "產生筆記需要你自己的 Claude 訂閱。Claude Code 會把相關投影片圖片、文字和逐字稿片段送到 Claude，並使用你的訂閱額度。框選投影片或選取筆記向 AI 助教提問時，相關課程內容也會送到你選用的 Claude 或 Codex 服務。",
    ],
  ],
  install: "在本機安裝",
  guide: "完整安裝說明",
  copy: "複製指令",
  copied: "已複製",
  selected: "已選取指令",
  tools:
    "準備好 Git、Node.js 22、pnpm 10.17.0、Python 3.12、uv、Poppler 和 FFmpeg。使用 PowerPoint 另需 LibreOffice。安裝 Claude Code 並登入訂閱帳號後，在終端機執行下列指令。",
  first:
    "打開 <code>http://localhost:5173</code>，按「新增課程」。先拖入一份有權交給 Claude 處理的簡報和課堂錄影，按「產生筆記」，選好簡報後按「開始」。",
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
  caption: "Actual screenshots from a fictional astronomy course.",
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
      "You install Marginalia on your computer. Slide matching and transcription run locally. The first transcription downloads a Whisper model. Your course files and Markdown notes stay on disk.",
    ],
    [
      "What gets sent out?",
      "Generating notes requires your own Claude subscription. Claude Code sends relevant slide images, text and transcript excerpts to Claude and uses your allowance. You can also select a slide region or a passage to ask the study assistant about it. This sends course context to the service you select, Claude or Codex.",
    ],
  ],
  install: "Install locally",
  guide: "Full setup guide",
  copy: "Copy",
  copied: "Copied",
  selected: "Selected",
  tools:
    "You’ll need Git, Node.js 22, pnpm 10.17.0, Python 3.12, uv, Poppler and FFmpeg. For PowerPoint, add LibreOffice. Install Claude Code, sign in with your subscription, then run these commands in a terminal.",
  first:
    "Open <code>http://localhost:5173</code> and choose 新增課程 (New course). Drag in a deck and a recording you have permission to share with Claude. Click 產生筆記 (Generate notes), select the deck and click 開始 (Start).",
  share: "Export a read-only course",
  license: "MIT license",
  top: "Back to top",
};
