export type NoteStatus = "generated" | "reviewed" | "edited" | "skipped";

export type Course = {
  id: string;
  /** Stays with it when it is renamed; another one made later under the same id has its own. */
  uid?: string;
  title: string;
  subtitle?: string;
  deckCount: number;
  videoCount: number;
  updatedAt?: string;
};

export type Deck = {
  id: string;
  title: string;
  slideCount: number;
  hidden?: boolean;
  date?: string;
  width?: number;
  height?: number;
  rendered?: boolean;
  /** The pictures were made from an older file. */
  stale?: boolean;
  /** Pages with a note (local mode only). */
  noteCount?: number;
};
export type Video = {
  id: string;
  title: string;
  duration: number;
  transcriptStatus?: string;
  kind?: string;
  source?: string;
  date?: string;
};
export type Range = { video: string; start: number; end: number };
export type Slide = {
  index: number;
  title: string;
  text?: string;
  image?: string;
  thumb?: string;
  ranges: Range[];
  note: { status: NoteStatus; updatedAt: string } | null;
};
export type CourseDetail = {
  info: Pick<Course, "id" | "uid" | "title" | "subtitle" | "updatedAt"> & {
    videoUrls?: Record<string, string>;
    hiddenDecks?: string[];
  };
  decks: Deck[];
  videos: Video[];
  status?: string | Record<string, unknown>;
};
export type DeckDetail = { deck: Deck; slides: Slide[] };
export type Note = {
  markdown: string;
  meta: { status: NoteStatus; updatedAt?: string };
  review: unknown;
  /** Names this exact text; null while there is no note. Saving sends it back so nothing newer is overwritten. */
  version: string | null;
};
export type Transcript = { start: number; end: number; text: string };
export type AlignmentSegment = {
  video: string;
  start: number;
  end: number;
  deck: string | null;
  slide: number | null;
  score?: number;
  manual?: boolean;
};
export type Alignment = {
  videos: Record<string, unknown>;
  segments: AlignmentSegment[];
};
export type Job = {
  id: string;
  course: string;
  kind: string;
  state: "queued" | "running" | "done" | "failed" | "cancelled";
  progress: number;
  message: string;
  error?: string;
  steps: { name: string; state: string; progress: number; message: string }[];
  createdAt?: string;
  startedAt?: string;
  finishedAt?: string;
  params?: {
    decks?: string[] | null;
    videos?: string[] | null;
    slides?: number[] | null;
    recording?: string;
    options?: Record<string, unknown>;
  };
};
export type JobRequest = {
  kind: "pipeline" | "render" | "generate" | "review" | "exam" | "export";
  decks?: string[];
  videos?: string[];
  slides?: number[];
  options?: Record<string, unknown>;
};
export type UploadResult = {
  saved: string[];
  rejected?: { name: string; reason: string }[];
  /** Files the course already had, byte for byte. */
  unchanged?: string[];
  /** The files are in, but reading them failed; `scan` tries that again. */
  scanFailed?: boolean;
};
/** What an exported site would contain (GET export). */
export type ExportContents = {
  decks: number;
  slides: number;
  notes: number;
  editedNotes: number;
  speakerNotes: number;
  transcripts: number;
  unconverted: string[];
  exams: {
    id: string;
    title: string;
    sections: number;
    /** Of those, the ones the user wrote or changed. */
    editedSections: number;
    questions: number;
    /** How many sections and questions are left out for using something that is not public. */
    withheld: number;
  }[];
  videos: { id: string; title: string }[];
};
export type ExportInfo = {
  contents: ExportContents;
  /** Of `contents` and everything behind it; an export is accepted only for the version the user was shown. */
  version: string;
  latest: { job: string; createdAt: string; base: string; size: number } | null;
};
/** Something deleted from the UI that can still be put back. */
export type TrashEntry = {
  token: string;
  kind: "course" | "deck" | "video" | "exam" | "upload";
  title: string;
  course: string | null;
  courseTitle?: string | null;
  deletedAt: string;
  damaged?: false;
};
/** An entry whose record cannot be read: it is still on disk, but there is no telling what it was. */
export type DamagedTrash = { token: string; damaged: true };
export type Account = {
  id: string;
  provider: "claude" | "codex";
  label: string;
  plan?: string;
  loggedIn: boolean;
  loginCommand?: string;
  models: { id: string; label: string }[];
  efforts: string[];
};

export type Region = { x: number; y: number; w: number; h: number };
export type VideoTime = { video: string; time: number };
export type ChatContext = {
  deck: string;
  slide: number;
  selection?: { text: string; source: "note" | "transcript" };
  region?: Region;
};
export type ChatRequest = {
  course: string;
  chatId: string | null;
  mode: string;
  account: string;
  model: string;
  effort: string;
  context: ChatContext;
  message: string;
};
export type ChatEvent = {
  type: "start" | "text" | "tool" | "done" | "error";
  chatId?: string;
  delta?: string;
  title?: string;
  detail?: string;
  message?: string;
  cost?: number;
};
export type ChatMessage = { role: string; content: string; createdAt?: string };
export type ChatSummary = {
  id: string;
  title: string;
  mode: string;
  updatedAt?: string;
};
export type Chat = ChatSummary & { messages: ChatMessage[] };
export type StaticDeck = DeckDetail & {
  notes: Record<
    string,
    { markdown: string; meta?: Note["meta"]; review?: Note["review"] }
  >;
};
