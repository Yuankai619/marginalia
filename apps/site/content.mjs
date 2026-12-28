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

/** Tabs above the demo, the scenes behind the use cases, and what each step of a tour is about: demo/tour.ts. */
export const zh = {
  lang: "zh-TW",
  locale: "zh_TW",
  name: "繁體中文",
  path: "",
  title: "Marginalia 把上課錄影變成逐頁筆記",
  description:
    "用投影片和課堂錄影整理繁體中文筆記，點時間就能重聽原話。錄課和開會也能分出誰說了什麼。直接在網頁上試玩。",
  skip: "跳到主要內容",
  theme: "深色模式",
  start: "開始使用",
  download: "下載桌面版",
  source: "從原始碼安裝網頁版",
  headline: "<span>把上課錄影</span><span>變成<mark>逐頁筆記</mark></span>",
  intro:
    "Marginalia 比對投影片和錄影，把老師的解說寫在每一頁旁邊。想再聽一次，點筆記裡的時間就回到那一秒。",
  demo: {
    label: "操作示範",
    frame: "Marginalia 示範，可以操作",
    poster:
      "Marginalia 的閱讀畫面。左邊是月相投影片和老師的逐字稿，右邊是附有錄影時間的筆記。",
    tag: "預寫內容，無聲",
    failed: "示範沒有載入，先看這張圖。",
    retry: "重試",
    note: "示範內容，回答和批語是預先寫好的，沒有呼叫模型。錄影和錄音沒有聲音。畫面來自網頁版，你輸入的東西不會離開這一頁。黃色底的逐字稿是示範標出來的，產品用錄影字幕顯示同一句。",
    next: "用在自己的課",
    pause: "暫停示範",
    resume: "繼續示範",
    play: "播放示範",
    reset: "重來",
    tabs: {
      read: {
        name: "逐頁閱讀",
        try: "點筆記裡的 02:16，錄影會跳到那一句。",
        more: { replay: "重聽 02:16", slides: "沒有錄影的課" },
      },
      record: {
        name: "錄課與會議",
        try: "按「測試麥克風」開始。你的麥克風不會打開。",
        more: { meeting: "改錄線上會議", speakers: "看分好人的逐字稿" },
      },
      tutor: {
        name: "問助教",
        try: "選一題，再點回答裡的時間。",
        ask: {
          shadow: "月相是地球的影子嗎？",
          quarter: "傍晚的半月是上弦嗎？",
          eclipse: "為什麼不常有月食？",
        },
      },
      exam: {
        name: "考前複習",
        try: "選一個答案，再交卷。",
        help: {
          sample: "填入示範答案",
          quiz: "回模擬考",
          "page-4": "看第 4 頁投影片",
          handout: "看講義",
        },
      },
    },
    steps: {
      "read-time": "點筆記裡的 02:16，錄影就從這一句開始播。",
      "read-said": "「逐字稿」列出老師講這一頁時說的每一句。",
      "read-turn": "翻到下一頁，筆記、逐字稿和錄影時間一起換。",
      "record-start": "選麥克風，確認音量表會動，就開始錄。",
      "record-split": "停止後自動轉成逐字稿，並分成幾位說話者。",
      "record-name": "把「說話者 1」改成林老師。本人同意後，可以存下聲紋。",
      "record-again": "再錄第二場，林老師的名字自動出現。",
      "tutor-ask": "問問題時，助教會先讀這一頁的筆記和逐字稿。",
      "tutor-cite": "回答附上老師講到的時間，點了就能聽。",
      "exam-answer": "模擬考從你選的投影片出題，像線上考試一樣作答。",
      "exam-explain": "交卷後看對錯和詳解，相關的投影片就在下面。",
      "exam-grade": "簡答題請 AI 批改，看看漏寫了哪個要點。",
    },
    scenes: {
      replay: "請假那堂課的錄影停在 02:16，字幕是老師當時說的話。",
      handout:
        "講義把考試範圍整理成幾節，重點配上投影片。示範的考試範圍是固定的。",
      meeting: "兩個音量表分別是你的麥克風和會議的聲音。都會動，就能開始錄製。",
      speakers: "現在只看柏宇說的話。用右上的選單換人，或看全部發言。",
      voiceprint: "填上名字。勾選同意才會存聲紋，不勾也能改名。",
      library: "聲紋庫列出存過的人。每個樣本都能單獨移除。",
      slides: "這份投影片沒有錄影。筆記開頭會註明是根據投影片整理的。",
      export:
        "取消勾選不想公開的內容，再按「開始匯出」看結果。示範不會產生 ZIP。",
    },
  },
  casesTitle: "什麼時候用得上",
  try: "在示範裡打開",
  cases: [
    {
      scene: "handout",
      title: "期中考前，複習半學期的課",
      text: "修課的學生要在幾天內看完好幾份投影片。勾選考試範圍，就會產生一份講義和一份模擬考，有考古題也能放進去。答錯了，詳解會指回那一頁。",
      alt: "考前複習的講義，一段月相週期的重點，下面附投影片。",
    },
    {
      scene: "replay",
      title: "請假之後補課",
      text: "缺課的學生拿到老師的錄影，不必從頭看兩小時。先讀每頁的筆記，看不懂再點時間，只聽那一段。",
      alt: "錄影播放器停在 02:16，下方字幕是老師說的話。",
    },
    {
      scene: "record",
      title: "上課當場錄音",
      text: "想專心聽課的學生，先徵得老師同意，用筆電錄下來。下課後就有逐字稿，老師和同學的話分開列。只錄聲音不會對應到投影片，要對應就連畫面一起錄。網頁版和桌面版都能錄。",
      alt: "新增錄製的畫面，可以選「只錄麥克風」或「畫面與聲音」。",
    },
    {
      scene: "meeting",
      title: "在 Google Meet 或 Teams 開會",
      text: "開會的人想留下紀錄，又不想請機器人加入會議。桌面版可以直接錄螢幕、電腦的聲音和麥克風，其他程式的聲音也可能錄進去。用網頁版就分享會議分頁並勾選分頁音訊，電腦版 Chrome 和 Edge 最穩定。",
      alt: "錄製前的測試，麥克風和共享聲音各有一個音量表。",
    },
    {
      scene: "speakers",
      title: "研討會後，查是誰說的",
      text: "研究生開完 lab meeting，記得有人答應補測試照，忘了是誰。只看某一個人的發言，再點時間回去聽。",
      alt: "依說話者篩選的逐字稿，只留下柏宇的發言。",
    },
    {
      scene: "slides",
      title: "只有投影片，沒有錄影",
      text: "老師只給 PDF 或 PowerPoint，也能整理成筆記。筆記會註明是根據投影片寫的，不會假裝老師講過。",
      alt: "望遠鏡投影片的筆記，開頭註明課堂未講解。",
    },
    {
      scene: "export",
      title: "把整理好的課分享給同學",
      text: "整理筆記的人把課程匯出成唯讀網站，放到任何靜態空間，同學用瀏覽器就能讀。匯出前可以拿掉逐字稿。錄影不會包進去，要另外提供公開網址。分享前先確認教材可以公開。",
      alt: "匯出網站的視窗，列出會公開的投影片、筆記和逐字稿。",
    },
  ],
  voice: {
    title: "錄完就知道誰說了什麼",
    alt: "編輯說話者的視窗，可以填姓名，並勾選已取得本人同意才儲存聲紋。",
    facts: [
      [
        "不用先錄聲紋",
        "第一次錄就會分成「說話者 1」、「說話者 2」。改一次名字，整份逐字稿一起換。聽不準的句子會標成「不確定」。",
      ],
      [
        "存聲紋要本人同意",
        "每次新增聲紋樣本前，都要取得本人同意。手動改名預設不存聲紋，確認建議姓名會一併儲存這次的樣本。存過的人，下次錄製符合時會自動填上名字。",
      ],
      [
        "聲紋留在這台電腦",
        "分辨說話者和比對聲紋都在本機執行，聲紋不會送給 Claude 或 Codex，也不會放進匯出的網站。聲紋庫裡可以隨時刪除。",
      ],
    ],
    limit:
      "網頁版和桌面版都能錄。桌面版的錄製在 Linux 上操作過，macOS 和 Windows 還沒在實機測過。錄製前請先取得所有人同意。",
    try: "試著幫說話者改名",
    library: "看聲紋庫",
  },
  preview:
    "桌面版目前是預覽版。macOS 和 Windows 版在 GitHub 的機器上成功處理過一段合成對話，畫面和錄製還沒有人在實機上操作過。",
  updates: "桌面版會自動檢查更新。有新版時，程式會提醒你，由你決定是否更新。",
  privacy:
    "課程和錄影留在你的電腦。產生筆記和使用助教需要自己的 Claude 或 Codex 帳號，相關內容會傳送給你選用的服務。",
  dependencies:
    "首次開啟時，Marginalia 會檢查需要另裝的 FFmpeg、Poppler 和匯入 .pptx 所需的 LibreOffice，並提供安裝指令。要產生筆記或使用助教，請安裝 Claude Code 並登入。若使用 Codex，請安裝 Codex CLI 並登入。",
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
  title: "Marginalia: lecture notes, slide by slide",
  description:
    "Turn slides and lecture recordings into Traditional Chinese notes linked to the original video, and see who said what in a class or meeting. Try it on the page.",
  skip: "Skip to content",
  theme: "Dark mode",
  start: "Get started",
  download: "Download for desktop",
  source: "Install from source",
  headline: "Lecture notes, <mark>slide by slide</mark>",
  intro:
    "Marginalia matches slides to a lecture recording and writes down what the teacher said about each one. Click a time to hear it again. The interface is mainly in Traditional Chinese; exam prep also has English controls. Notes are written in Traditional Chinese.",
  demo: {
    label: "Demo",
    frame: "Interactive Marginalia demo, in Traditional Chinese",
    poster:
      "The Marginalia reader in Traditional Chinese: a slide on moon phases with the teacher’s transcript, beside notes with timestamps.",
    tag: "Prewritten, no sound",
    failed: "The demo didn’t load. Here is a picture of it.",
    retry: "Try again",
    note: "This is sample content. Answers and grading were written in advance, and no model is called. The recordings are silent. It shows the web app, and nothing you type leaves this page. The yellow line in the transcript is added by the demo; the app shows the same sentence as a video caption.",
    next: "Use it with your own course",
    pause: "Pause demo",
    resume: "Resume demo",
    play: "Play demo",
    reset: "Start over",
    tabs: {
      read: {
        name: "Read",
        try: "Click 02:16 in the notes. The video jumps to that sentence.",
        more: { replay: "Replay 02:16", slides: "A course without video" },
      },
      record: {
        name: "Record",
        try: "Click 測試麥克風 (Test microphone). Yours stays off.",
        more: { meeting: "Record a call", speakers: "See who said what" },
      },
      tutor: {
        name: "Ask a tutor",
        try: "Pick a question, then click a time in the answer.",
        ask: {
          shadow: "Are phases Earth’s shadow?",
          quarter: "Which half moon at dusk?",
          eclipse: "Why are eclipses rare?",
        },
      },
      exam: {
        name: "Exam prep",
        try: "Pick an answer, then click 交卷並對答案 (Submit).",
        help: {
          sample: "Fill in an answer",
          quiz: "Back to the exam",
          "page-4": "See slide 4",
          handout: "See the handout",
        },
      },
    },
    steps: {
      "read-time":
        "Click 02:16 in the notes and the video plays from that sentence.",
      "read-said":
        "The 逐字稿 (Transcript) tab lists what the teacher said on this slide.",
      "read-turn":
        "On the next slide, the notes, transcript and times all change together.",
      "record-start":
        "Test the microphone, check that the meter moves, then start.",
      "record-split": "When you stop, you get a transcript split by speaker.",
      "record-name":
        "Rename 說話者 1 (Speaker 1) to 林老師 (Teacher Lin). If Lin agrees, save the voiceprint too.",
      "record-again": "In the second recording, Lin’s name appears by itself.",
      "tutor-ask":
        "The tutor reads the notes and transcript for this slide before it answers.",
      "tutor-cite":
        "Answers cite the moment the teacher said it. Click to listen.",
      "exam-answer":
        "The mock exam comes from the slides you choose. Answer it like an online test.",
      "exam-explain":
        "Hand it in to see the solution, with the slide it comes from.",
      "exam-grade":
        "Ask the AI to grade a written answer and see which point is missing.",
    },
    scenes: {
      replay:
        "The missed lecture, opened at 02:16. The caption is what the teacher said.",
      handout:
        "The handout turns the exam scope into a few sections with the key slides. The scope is fixed in this demo.",
      meeting:
        "One meter is your microphone, the other is the call. When both move, you can start.",
      speakers:
        "This shows only what 柏宇 said. Use the menu to pick someone else, or 全部發言 for everyone.",
      voiceprint:
        "Type a name. The voiceprint is saved only if you tick the consent box; renaming works without it.",
      library:
        "The voiceprint library lists everyone you saved. You can remove any single sample.",
      slides:
        "This deck has no recording. The notes say at the top that they are based on the slides alone.",
      export:
        "Untick what should stay private, then click 開始匯出 (Export) to see the result. The demo makes no ZIP.",
    },
  },
  casesTitle: "When it helps",
  try: "Open in the demo",
  cases: [
    {
      scene: "handout",
      title: "Reviewing half a semester before midterms",
      text: "You have several decks to get through in a few days. Tick what the exam covers to get one handout and one mock exam. Past papers can go in too. When you miss a question, the solution points back to the slide.",
      alt: "An exam handout on moon phases in Traditional Chinese, with a slide in the text.",
    },
    {
      scene: "replay",
      title: "Catching up after missing a class",
      text: "The teacher shared the recording, and you don’t have two hours. Read the notes slide by slide and play only the parts you don’t follow.",
      alt: "The video player at 02:16 with the teacher’s words as a caption.",
    },
    {
      scene: "record",
      title: "Recording a lecture in the room",
      text: "You’d rather listen than type. With the teacher’s permission, record on your laptop. Afterwards the transcript separates the teacher from the students. Sound alone can’t be matched to slides, so record the screen too if you need that. Both the web and desktop apps can record.",
      alt: "The new recording screen, with a choice of microphone only or screen and sound.",
    },
    {
      scene: "meeting",
      title: "Meeting on Google Meet or Teams",
      text: "You want a record of the call without inviting a bot. The desktop app records your screen, computer audio and microphone directly, and may pick up sound from other programs. In the web app, share the meeting tab and tick its audio option. Chrome and Edge on a computer work best.",
      alt: "The sound check before recording, with one meter for the microphone and one for the call.",
    },
    {
      scene: "speakers",
      title: "Finding out who said it after a seminar",
      text: "Someone in the lab meeting promised the test photos, but who? Show one person’s lines at a time, then click a time to listen again.",
      alt: "A transcript filtered to a single speaker.",
    },
    {
      scene: "slides",
      title: "Slides only, no recording",
      text: "A PDF or PowerPoint is enough for notes. They say they’re based on the slides, and never pretend the teacher said something.",
      alt: "Notes for a telescope slide, marked as not covered in class.",
    },
    {
      scene: "export",
      title: "Sharing a finished course with classmates",
      text: "Export the course as a read-only website and put it on any static host. Classmates only need a browser. You can leave the transcripts out. Videos aren’t included, so add a public link if you have one. Check that you’re allowed to publish the material first.",
      alt: "The export window, listing the slides, notes and transcripts that will be public.",
    },
  ],
  voice: {
    title: "See who said what",
    alt: "The speaker dialog in Traditional Chinese, with a name field and a consent box for saving the voiceprint.",
    facts: [
      [
        "No voice setup",
        "The first recording already separates Speaker 1 from Speaker 2. Change a name once and the whole transcript follows. Lines it can’t place are marked as uncertain.",
      ],
      [
        "Voiceprints need consent",
        "Get the person’s consent before adding each voiceprint sample. Renaming by hand doesn’t store a voiceprint by default, but confirming a suggested name also saves a sample from that recording. In later recordings a clear match gets the name automatically.",
      ],
      [
        "Voiceprints stay on your computer",
        "Telling speakers apart and matching voices both run locally. Voiceprints never go to Claude or Codex, or into an exported site. You can delete them at any time.",
      ],
    ],
    limit:
      "Both the web and desktop apps can record. We’ve used desktop recording on Linux, but haven’t tested it on physical macOS or Windows devices. Get everyone’s consent before you record.",
    try: "Try naming a speaker",
    library: "See the voiceprint library",
  },
  preview:
    "The desktop app is in preview. The macOS and Windows builds have processed a synthetic conversation on GitHub’s machines, but nobody has tried the interface or recording on physical devices yet.",
  updates:
    "The app checks for updates automatically. It will let you know when a new version is available. You decide whether to update.",
  privacy:
    "Courses and recordings stay on your computer. Generating notes and using the tutor require your own Claude or Codex account. Relevant content goes to the service you choose.",
  dependencies:
    "On first launch, Marginalia checks for FFmpeg, Poppler and LibreOffice (for .pptx imports) and shows how to install them. To generate notes or use the tutor, install Claude Code and sign in. If you use Codex, install the Codex CLI and sign in instead.",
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
