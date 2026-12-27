import {
  Captions,
  Check,
  ChevronLeft,
  ChevronRight,
  CircleAlert,
  CircleCheck,
  FileText,
  Film,
  LoaderCircle,
  MessageCircle,
  PanelLeft,
  Pencil,
  Play,
  RotateCw,
  Scan,
  ZoomIn,
} from "lucide-react";
import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { Navigate, useBlocker, useNavigate, useParams } from "react-router-dom";
import { toast } from "sonner";
import { AppShell } from "@/components/AppShell";
import { AgentPanel } from "@/components/agent/AgentPanel";
import { JobCard } from "@/components/course/JobCard";
import { Markdown } from "@/components/Markdown";
import {
  bothVersions,
  ConflictDialog,
} from "@/components/notes/ConflictDialog";
import { Lightbox } from "@/components/notes/Lightbox";
import { AskSelection } from "@/components/reader/AskSelection";
import { Filmstrip } from "@/components/reader/Filmstrip";
import { NoteChecks } from "@/components/reader/NoteChecks";
import { PagePicker } from "@/components/reader/PagePicker";
import { SlideStage } from "@/components/reader/SlideStage";
import { TranscriptList } from "@/components/reader/TranscriptList";
import { Badge } from "@/components/ui/badge";
import { Button, ButtonLink } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { MoreMenu } from "@/components/ui/menu";
import { ResizeHandle } from "@/components/ui/resize-handle";
import { EmptyState, LoadingState, RetryButton } from "@/components/ui/states";
import { Hint } from "@/components/ui/tooltip";
import { type PlayerState, VideoPlayer } from "@/components/VideoPlayer";
import { ConflictError, emptyNote, type Saved } from "@/lib/adapter";
import { UPLOAD_PLACEHOLDER } from "@/lib/assets";
import { data } from "@/lib/data";
import { STRINGS } from "@/lib/i18n";
import { jobFinished } from "@/lib/job-view";
import { adoptDraft, keepDraft, keptDraft, rememberPlace } from "@/lib/keep";
import { checkSummary, noteDigest, reviewView } from "@/lib/review";
import { tabKeys } from "@/lib/tab-keys";
import type {
  ChatContext,
  CourseDetail,
  DeckDetail,
  Note,
  NoteStatus,
  Transcript,
  VideoTime,
} from "@/lib/types";
import { useJobs } from "@/lib/use-jobs";
import { useMediaQuery, useStored, useViewportWidth } from "@/lib/use-stored";
import { useTitle } from "@/lib/use-title";
import { clamp, cn, errorMessage } from "@/lib/utils";
import { formatTime, videoSource } from "@/lib/video";

const STATUS: Record<
  NoteStatus,
  {
    label: string;
    hint: string;
    tone: "neutral" | "success" | "brand" | "warning";
  }
> = {
  generated: {
    label: "AI 初稿",
    hint: "AI 寫好了，還沒檢查過",
    tone: "warning",
  },
  reviewed: {
    label: "已檢查",
    hint: "AI 對照投影片和逐字稿檢查過",
    tone: "success",
  },
  edited: {
    label: "你改過",
    hint: "之後產生筆記不會蓋掉你改的內容",
    tone: "brand",
  },
  skipped: {
    label: "略過",
    hint: "老師沒有講這一頁，筆記只依投影片寫",
    tone: "neutral",
  },
};

// CodeMirror is only needed once someone edits; keep it out of the reading bundle.
const NoteEditor = lazy(() =>
  import("@/components/notes/NoteEditor").then((m) => ({
    default: m.NoteEditor,
  })),
);

type Part = Transcript & { video: string };

// A lecture transcript covers many slides; keep finished ones so paging through a deck fetches each video once.
const transcripts = new Map<
  string,
  Promise<{ segments: Transcript[]; partial: boolean }>
>();
function lectureTranscript(courseId: string, video: string) {
  const key = `${courseId}\n${video}`;
  const cached = transcripts.get(key);
  if (cached) return cached;
  const request = data.transcript(courseId, video);
  transcripts.set(key, request);
  // Partial transcripts are still being written; failures should be retried.
  request.then(
    (result) => result.partial && transcripts.delete(key),
    () => transcripts.delete(key),
  );
  return request;
}

/** Kept apart from the note so a crash or a reload cannot take unsaved text with it. */
const draftOf = (courseId: string, deckId: string, slide: number) => [
  courseId,
  deckId,
  slide,
];

const SLIDE_MIN = 360;
const EDIT_W = 760;
const NOTE_W = { min: 340, max: 860, default: 480 };
const AGENT_W = { min: 320, max: 560, default: 380 };
const between = (min: number, max: number) => (value: unknown) =>
  typeof value === "number" && value >= min && value <= max;
const isPanes = (value: unknown) =>
  !!value &&
  typeof value === "object" &&
  "slides" in value &&
  "notes" in value &&
  "agent" in value;

type Panes = { slides: boolean; notes: boolean; agent: boolean };
type Tab = "note" | "transcript" | "checks";

export function Reader() {
  const { courseId = "", deckId = "", slide: slideParam = "1" } = useParams();
  const navigate = useNavigate();
  const slideIndex = Math.trunc(Number(slideParam)) || 1;
  const desktop = useMediaQuery("(min-width: 1100px)");
  const mobile = !useMediaQuery("(min-width: 768px)");
  // Portrait phones pin the slide above the notes; a phone on its side has room for them side by side.
  const landscape = useMediaQuery("(orientation: landscape)");
  const pinned = mobile && !landscape;

  const [deck, setDeck] = useState<DeckDetail | null>(null);
  const [course, setCourse] = useState<CourseDetail | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<Note | null>(null);
  const [noteError, setNoteError] = useState<string | null>(null);
  const [transcript, setTranscript] = useState<Part[] | null>(null); // null while loading
  const [transcriptFailed, setTranscriptFailed] = useState(false);
  const [attempt, setAttempt] = useState(0); // bumped to read the note and transcript again
  const [picking, setPicking] = useState(false);
  const [zoomed, setZoomed] = useState(false);
  const [slideOpen, setSlideOpen] = useState(false); // portrait phones, while editing
  const [regenerating, setRegenerating] = useState(false);
  const editButton = useRef<HTMLButtonElement>(null);
  const agentToggle = useRef<HTMLButtonElement>(null);
  const [editing, setEditing] = useState(false);
  const [draft, setDraftState] = useState("");
  // save() may wait for uploads; it reads the draft as it is then, not as it was when save started.
  const draftRef = useRef("");
  const setDraft = useCallback((value: string) => {
    draftRef.current = value;
    setDraftState(value);
  }, []);
  const [saving, setSaving] = useState(false);
  const [savedAt, setSavedAt] = useState<Date | null>(null);
  const [discarding, setDiscarding] = useState(false);
  // The version the draft is written on top of; the server refuses to replace anything newer.
  const onto = useRef<string | null>(null);
  const [conflict, setConflict] = useState<Saved | null>();
  const [unkept, setUnkept] = useState(false); // the browser would not store the draft
  const [tab, setTab] = useState<Tab>("note");
  const [player, setPlayer] = useState<VideoTime | null>(null);
  const playerState = useRef<PlayerState | null>(null);
  const [playback, setPlayback] = useState<VideoTime | null>(null);
  const [selection, setSelection] = useState<ChatContext["selection"]>();
  const [region, setRegion] = useState<ChatContext["region"]>();
  const [panes, setPanes] = useStored<Panes>(
    "marginalia:panes",
    {
      slides: true,
      notes: true,
      agent: data.editable && window.innerWidth >= 1680,
    },
    isPanes,
  );
  // Phones show the slide pinned above the notes (「閱讀」) or the assistant on its own.
  const [mobilePane, setMobilePane] = useState<"read" | "agent">("read");
  const [noteWidth, setNoteWidth] = useStored(
    "marginalia:note-width",
    NOTE_W.default,
    between(NOTE_W.min, NOTE_W.max),
  );
  const [editWidth, setEditWidth] = useStored(
    "marginalia:edit-width",
    EDIT_W,
    between(NOTE_W.min, NOTE_W.max),
  );
  const [agentWidth, setAgentWidth] = useStored(
    "marginalia:agent-width",
    AGENT_W.default,
    between(AGENT_W.min, AGENT_W.max),
  );
  const notesScope = useRef<HTMLDivElement>(null);
  const agentOpen =
    data.editable && (mobile ? mobilePane === "agent" : panes.agent);
  const [agentMounted, setAgentMounted] = useState(agentOpen);
  useEffect(() => {
    if (agentOpen) setAgentMounted(true);
  }, [agentOpen]);

  // Stored widths come from whatever window they were set in; fit them to this one so no pane is pushed off-screen.
  const viewport = useViewportWidth();
  const agentDocked = desktop && agentOpen;
  const agentMax = Math.max(
    AGENT_W.min,
    Math.min(AGENT_W.max, viewport - SLIDE_MIN - NOTE_W.min),
  );
  const agentShown = agentDocked ? Math.min(agentWidth, agentMax) : 0;
  const noteMax = Math.max(
    NOTE_W.min,
    Math.min(NOTE_W.max, viewport - agentShown - SLIDE_MIN),
  );
  // Editing keeps its own width (default wide enough for the side-by-side preview), so it never disturbs reading.
  const noteShown = Math.min(
    editing && desktop ? editWidth : noteWidth,
    noteMax,
  );
  const setNoteShown = editing && desktop ? setEditWidth : setNoteWidth;

  const dirty = editing && !!note && draft !== note.markdown;
  const blocker = useBlocker(dirty || saving);

  useEffect(() => {
    if (!dirty && !saving) return;
    const unload = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener("beforeunload", unload);
    return () => window.removeEventListener("beforeunload", unload);
  }, [dirty, saving]);

  const loadDeck = useCallback(() => {
    setError(null);
    data.course(courseId).then(setCourse, () => setCourse(null));
    data
      .deck(courseId, deckId)
      .then(setDeck, (reason) => setError(errorMessage(reason)));
  }, [courseId, deckId]);
  useEffect(loadDeck, [loadDeck]);

  // A finished job may have written this page's note, its check or the slides themselves.
  const editingRef = useRef(false);
  editingRef.current = editing;
  const { jobs, start, cancel } = useJobs(courseId, (done) => {
    loadDeck();
    transcripts.clear();
    if (!editingRef.current) setAttempt((old) => old + 1);
    if (done.state === "failed" && done.params?.slides)
      toast.error("沒有完成", { description: done.error || done.message });
  });
  const job =
    jobs.find(
      (item) =>
        !jobFinished(item) &&
        ["pipeline", "render", "generate", "review"].includes(item.kind) &&
        (!item.params?.decks || item.params.decks.includes(deckId)) &&
        (!item.params?.slides || item.params.slides.includes(slideIndex)),
    ) ?? null;
  // The newest try at converting this deck, when it failed: why, and a way to try again.
  const converting = jobs.find(
    (item) =>
      ["pipeline", "render"].includes(item.kind) &&
      (!item.params?.decks || item.params.decks.includes(deckId)),
  );
  const conversionFailed =
    converting?.state === "failed" ? converting : undefined;
  const runOnPage = async (kind: "generate" | "review") => {
    try {
      await start({
        kind,
        decks: [deckId],
        slides: [slideIndex],
      });
    } catch (reason) {
      toast.error("無法開始", { description: errorMessage(reason) });
    }
  };

  /** The page may have been open for a while: look again before replacing what is there now. */
  const regenerate = async () => {
    const now = await data.note(courseId, deckId, slideIndex);
    if (now.meta.status === "edited") {
      setNote(now);
      throw new Error("你在別的地方改過這頁筆記，所以沒有重新產生。");
    }
    await runOnPage("generate");
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: another page starts clean
  useEffect(() => {
    setNote(null);
    setEditing(false);
    setSavedAt(null);
    setSelection(undefined);
    setRegion(undefined);
    setPicking(false);
    setTranscript(null);
    setConflict(undefined);
    setUnkept(false);
  }, [courseId, deckId, slideIndex]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `attempt` asks for the note again
  useEffect(() => {
    let active = true;
    setNoteError(null);
    const load = async () => {
      const value = await data.note(courseId, deckId, slideIndex);
      const parts = draftOf(courseId, deckId, slideIndex);
      const kept = data.editable
        ? (keptDraft(parts) ?? (await adoptDraft(parts)))
        : null;
      // Someone who is already typing keeps their text.
      if (!active || editingRef.current) return;
      setNote(value);
      setDraft(value.markdown);
      onto.current = value.version;
      if (!kept) return;
      if (kept.markdown === value.markdown) {
        keepDraft(parts, null);
        return;
      }
      setDraft(kept.markdown);
      // Still the version it was written on: if the note changed since, saving asks which one to keep.
      onto.current = kept.version;
      setTab("note");
      setEditing(true);
      toast("已還原上次沒儲存的修改", {
        description:
          kept.version === value.version
            ? undefined
            : STRINGS["zh-TW"].draftChanged,
      });
    };
    load().catch((reason) => active && setNoteError(errorMessage(reason)));
    return () => {
      active = false;
    };
  }, [courseId, deckId, slideIndex, setDraft, attempt]);

  /** Backs the draft up on every change, so not even the last keystroke before a reload is lost. */
  const backUp = (markdown: string, base: string) =>
    setUnkept(
      !keepDraft(
        draftOf(courseId, deckId, slideIndex),
        markdown === base ? null : { markdown, base, version: onto.current },
      ),
    );
  const change = (markdown: string) => {
    setDraft(markdown);
    if (editingRef.current && note) backUp(markdown, note.markdown);
  };
  const dropDraft = () =>
    keepDraft(draftOf(courseId, deckId, slideIndex), null);

  const digest = useMemo(() => note && noteDigest(note.markdown), [note]);

  const current =
    deck?.slides.find((item) => item.index === slideIndex) ?? deck?.slides[0];
  const ranges = current?.ranges ?? [];
  const rangeKey = ranges
    .map((range) => `${range.video}@${range.start}-${range.end}`)
    .join(",");

  // biome-ignore lint/correctness/useExhaustiveDependencies: rangeKey captures the ranges, `attempt` asks again
  useEffect(() => {
    let active = true;
    setTranscriptFailed(false);
    const videos = [...new Set(ranges.map((range) => range.video))];
    Promise.all(
      videos.map(async (video) => {
        const { segments } = await lectureTranscript(courseId, video);
        return segments
          .filter((part) =>
            ranges.some(
              (range) =>
                range.video === video &&
                part.end >= range.start &&
                part.start <= range.end,
            ),
          )
          .map((part) => ({ ...part, video }));
      }),
    )
      .then((parts) => active && setTranscript(parts.flat()))
      .catch(() => {
        if (!active) return;
        setTranscript([]);
        setTranscriptFailed(true);
      });
    return () => {
      active = false;
    };
  }, [courseId, rangeKey, slideIndex, attempt]);

  const slideCount = deck?.slides.length ?? 0;
  useEffect(() => {
    if (slideIndex >= 1 && slideIndex <= slideCount)
      rememberPlace(courseId, deckId, slideIndex);
  }, [courseId, deckId, slideIndex, slideCount]);
  // The next page is what the reader opens most; have its picture ready.
  const nextImage = deck?.slides[slideIndex]?.image;
  useEffect(() => {
    if (nextImage) new Image().src = nextImage;
  }, [nextImage]);
  useTitle(
    current && `第 ${current.index} 頁`,
    deck?.deck.title,
    course?.info.title,
  );

  const playerVideo = player?.video;
  const captions = useMemo(
    () => (transcript ?? []).filter((part) => part.video === playerVideo),
    [transcript, playerVideo],
  );
  const playable = useCallback(
    (video: string) => videoSource(course, courseId, video, data.editable),
    [course, courseId],
  );
  const canPlay = useCallback((video: string) => !!playable(video), [playable]);
  const deckPath = `/c/${encodeURIComponent(courseId)}/d/${encodeURIComponent(deckId)}`;
  const go = (index: number) => navigate(`${deckPath}/${index}`);
  const setAgent = (open: boolean) =>
    mobile
      ? setMobilePane(open ? "agent" : "read")
      : setPanes((old) => ({ ...old, agent: open }));
  const openAgent = () => setAgent(true);
  const source = useMemo(() => ({ courseId, deckId }), [courseId, deckId]);

  const save = async () => {
    if (!editing || saving || !data.editable) return false;
    setSaving(true);
    try {
      // A pasted image is a placeholder until its upload finishes; saving it would lose the image.
      while (uploads.current.size)
        await Promise.allSettled([...uploads.current]);
      const markdown = draftRef.current;
      if (UPLOAD_PLACEHOLDER.test(markdown)) {
        toast.error("筆記裡還有沒上傳完成的圖片", {
          description: "刪掉「上傳中」那一行，或重新貼上圖片後再儲存。",
        });
        return false;
      }
      // Saving marks the note `edited` (generation never overwrites it again), so only save real changes.
      if (markdown === note?.markdown) return true;
      const { meta, version } = await data.saveNote(
        courseId,
        deckId,
        slideIndex,
        markdown,
        onto.current,
      );
      showSaved({ markdown, meta, version });
      // Anything typed while the request was on its way is still unsaved.
      if (draftRef.current === markdown) dropDraft();
      else backUp(draftRef.current, markdown);
      setSavedAt(new Date());
      return true;
    } catch (reason) {
      if (reason instanceof ConflictError) setConflict(reason.current);
      else toast.error("儲存失敗", { description: errorMessage(reason) });
      return false;
    } finally {
      setSaving(false);
    }
  };
  /** Takes over what is saved now, here and in the page list. */
  const showSaved = (saved: Saved | null) => {
    onto.current = saved?.version ?? null;
    setNote((old) => ({ ...(old ?? emptyNote()), ...(saved ?? emptyNote()) }));
    setDeck(
      (old) =>
        old && {
          ...old,
          slides: old.slides.map((item) =>
            item.index === slideIndex
              ? {
                  ...item,
                  note: saved && {
                    status: saved.meta.status,
                    updatedAt: saved.meta.updatedAt ?? "",
                  },
                }
              : item,
          ),
        },
    );
  };
  const resolveConflict = (choice: "mine" | "theirs" | "both") => {
    if (conflict === undefined) return;
    const mine = draftRef.current;
    setConflict(undefined);
    if (choice === "mine") {
      onto.current = conflict?.version ?? null;
      void save();
      return;
    }
    showSaved(conflict);
    const saved = conflict?.markdown ?? "";
    if (choice === "both") {
      const both = bothVersions(mine, saved);
      setDraft(both);
      backUp(both, saved);
      return;
    }
    dropDraft();
    setDraft(saved);
    closeEditor();
    const { replaced, undo } = STRINGS["zh-TW"].conflict;
    toast(replaced, {
      duration: 10_000,
      action: {
        label: undo,
        onClick: () => {
          const parts = draftOf(courseId, deckId, slideIndex);
          keepDraft(parts, {
            markdown: mine,
            base: saved,
            version: conflict?.version ?? null,
          });
          // Reading the page again opens the draft in the editor.
          go(slideIndex);
          setAttempt((old) => old + 1);
        },
      },
    });
  };
  const saveRef = useRef(save);
  const startEditing = (markdown: string) => {
    setDraft(markdown);
    onto.current = note?.version ?? null;
    setSlideOpen(false);
    setEditing(true);
  };
  const closeEditor = () => {
    setEditing(false);
    // The button that opened the editor comes back once the header has rendered.
    requestAnimationFrame(() => editButton.current?.focus());
  };

  const uploads = useRef(new Set<Promise<unknown>>());
  const [uploading, setUploading] = useState(0);
  const uploadImage = (file: File, signal: AbortSignal) => {
    const request = data.uploadAsset(courseId, deckId, file, signal);
    uploads.current.add(request);
    setUploading(uploads.current.size);
    const settle = () => {
      uploads.current.delete(request);
      setUploading(uploads.current.size);
    };
    request.then(settle, settle);
    return request;
  };
  saveRef.current = save;

  const closeAgent = () => {
    setAgent(false);
    agentToggle.current?.focus();
  };
  const keyboard = (event: KeyboardEvent) => {
    // The assistant lies over the page on medium screens; Escape puts it away like any other overlay.
    if (
      event.key === "Escape" &&
      agentOpen &&
      !desktop &&
      !mobile &&
      !event.defaultPrevented &&
      !(event.target as HTMLElement | null)?.closest("[role='dialog']")
    )
      return closeAgent();
    if (blocker.state === "blocked" || editing) return;
    const target = event.target as HTMLElement | null;
    if (
      target?.closest(
        "input, textarea, select, video, [contenteditable]:not([contenteditable='false']), [role='separator'], [role='dialog']",
      ) ||
      event.altKey ||
      event.ctrlKey ||
      event.metaKey ||
      event.shiftKey
    )
      return;
    if (event.key === "ArrowLeft" && slideIndex > 1) {
      event.preventDefault();
      go(slideIndex - 1);
    }
    if (event.key === "ArrowRight" && deck && slideIndex < deck.slides.length) {
      event.preventDefault();
      go(slideIndex + 1);
    }
  };
  // Registered once; the ref always points at this render's handler (current slide, editing state).
  const keyboardRef = useRef(keyboard);
  keyboardRef.current = keyboard;
  useEffect(() => {
    const listener = (event: KeyboardEvent) => keyboardRef.current(event);
    window.addEventListener("keydown", listener);
    return () => window.removeEventListener("keydown", listener);
  }, []);

  const crumbs = [
    {
      label: course?.info.title ?? "課程",
      to: `/c/${encodeURIComponent(courseId)}`,
    },
    { label: deck?.deck.title ?? "投影片" },
  ];

  if (error)
    return (
      <AppShell crumbs={crumbs} readOnly={!data.editable}>
        <EmptyState
          tone="error"
          icon={CircleAlert}
          title="無法開啟這份投影片"
          description={error}
          action={
            <>
              <RetryButton onClick={loadDeck} />
              <ButtonLink
                variant="ghost"
                to={`/c/${encodeURIComponent(courseId)}`}
              >
                回到課程
              </ButtonLink>
            </>
          }
        />
      </AppShell>
    );
  if (!deck || !current)
    return (
      <AppShell crumbs={crumbs} readOnly={!data.editable} fill>
        {deck && !deck.slides.length ? (
          job ? (
            <div className="mx-auto w-full max-w-xl px-4 py-10">
              <JobCard job={job} onCancel={() => cancel(job.id)} />
            </div>
          ) : conversionFailed ? (
            <div className="mx-auto w-full max-w-xl px-4 py-10">
              <JobCard
                job={conversionFailed}
                onCancel={() => cancel(conversionFailed.id)}
                onRetry={async () => {
                  await start({ kind: "render", decks: [deckId] });
                }}
              />
            </div>
          ) : (
            <EmptyState
              icon={FileText}
              title="這份投影片還沒處理"
              description={
                data.editable
                  ? "先轉成圖片就能開始看，之後再產生筆記也可以。"
                  : undefined
              }
              action={
                data.editable && (
                  <Button
                    onClick={() =>
                      start({ kind: "render", decks: [deckId] }).catch(
                        (reason) =>
                          toast.error("無法開始", {
                            description: errorMessage(reason),
                          }),
                      )
                    }
                  >
                    轉換投影片
                  </Button>
                )
              }
            />
          )
        ) : (
          <LoadingState label="讀取投影片" />
        )}
      </AppShell>
    );

  if (slideIndex !== current.index)
    return (
      <Navigate
        replace
        to={`${deckPath}/${clamp(slideIndex, 1, deck.slides.length)}`}
      />
    );

  const view =
    data.editable && digest ? reviewView(note?.review, digest) : null;
  const summary = view && !view.stale ? checkSummary(view) : null;
  const status = note ? (STATUS[note.meta.status] ?? STATUS.generated) : null;
  const hasNote = !!note?.markdown.trim();
  const aspect =
    deck.deck.width && deck.deck.height
      ? deck.deck.width / deck.deck.height
      : 16 / 9;
  const videoTitle = (id: string) =>
    course?.videos.find((video) => video.id === id)?.title ?? id;

  const videoPlayer = player && playable(player.video) && (
    <VideoPlayer
      target={player}
      src={playable(player.video) ?? ""}
      title={videoTitle(player.video)}
      captions={captions}
      docked={pinned}
      compact={editing}
      memory={playerState}
      inset={!agentOpen || mobile ? 0 : desktop ? agentShown : 400}
      onClose={() => setPlayer(null)}
      onProgress={editing ? setPlayback : undefined}
    />
  );
  // A portrait phone has no room for the slide, the toolbar and the text at once: editing puts the slide away.
  const slideAway = pinned && (!!videoPlayer || (editing && !slideOpen));
  const slidesPane = (
    <section
      aria-label="投影片"
      className={cn(
        "flex min-w-0 flex-col bg-canvas",
        pinned ? "shrink-0 border-b border-hairline" : "min-h-0 flex-1",
      )}
    >
      <div className="flex h-11 shrink-0 items-center gap-2 border-b border-hairline px-3">
        <p
          className={cn(
            "min-w-0 flex-1 truncate text-[0.8125rem]",
            // The note header right below says the same; the buttons need the room.
            pinned && (editing ? "max-[374px]:invisible" : "invisible"),
          )}
        >
          <span className="nums mr-1.5 text-muted-foreground">
            第 {slideIndex} 頁
          </span>
          <span className="font-medium">{current.title}</span>
        </p>
        <div className="flex shrink-0 items-center gap-0.5">
          {pinned && editing && !videoPlayer && (
            <Button
              variant="ghost"
              size="sm"
              aria-expanded={slideOpen}
              onClick={() => setSlideOpen(!slideOpen)}
            >
              {slideOpen ? "收起投影片" : "看投影片"}
            </Button>
          )}
          {data.editable && !(pinned && editing) && (
            <Button
              variant="ghost"
              size="sm"
              aria-pressed={picking}
              onClick={() => setPicking(!picking)}
              className="hidden aria-pressed:bg-brand-soft aria-pressed:text-brand pointer-coarse:inline-flex"
            >
              <Scan /> {picking ? "取消框選" : "框選提問"}
            </Button>
          )}
          {current.image && (
            <Hint label="放大投影片">
              <Button
                variant="ghost"
                size="icon-sm"
                aria-label="放大投影片"
                onClick={() => setZoomed(true)}
              >
                <ZoomIn />
              </Button>
            </Hint>
          )}
          <Hint label="上一頁（←）">
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label="上一頁"
              disabled={slideIndex <= 1}
              onClick={() => go(slideIndex - 1)}
            >
              <ChevronLeft />
            </Button>
          </Hint>
          <PagePicker slides={deck.slides} current={slideIndex} onSelect={go} />
          <Hint label="下一頁（→）">
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label="下一頁"
              disabled={slideIndex >= deck.slides.length}
              onClick={() => go(slideIndex + 1)}
            >
              <ChevronRight />
            </Button>
          </Hint>
        </div>
      </div>
      {/* On a portrait phone the recording takes the slide's place: it shows the same slide, and both do not fit. */}
      {pinned && videoPlayer}
      <div
        hidden={slideAway}
        className={cn(
          slideAway ? "hidden" : "flex",
          pinned
            ? "px-3 py-2"
            : mobile
              ? "min-h-0 flex-1 p-3"
              : "min-h-0 flex-1 p-4 sm:p-6",
        )}
        style={
          pinned
            ? { aspectRatio: aspect, maxHeight: editing ? "25dvh" : "45dvh" }
            : undefined
        }
      >
        <SlideStage
          key={`${deckId}-${slideIndex}`}
          slide={current}
          aspect={aspect}
          selectable={data.editable}
          picking={picking}
          onSwipe={(step) => {
            const next = slideIndex + step;
            if (next >= 1 && next <= deck.slides.length) go(next);
          }}
          onRegion={(next) => {
            setPicking(false);
            setRegion(next);
            openAgent();
          }}
          below={
            !pinned && (
              <section
                aria-label="老師這頁說了什麼"
                className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-[8px] border border-hairline bg-background"
              >
                <header className="flex h-9 shrink-0 items-center gap-2 border-b border-hairline px-3 text-[0.78125rem]">
                  <Captions
                    className="size-3.5 text-muted-foreground"
                    aria-hidden
                  />
                  <span className="font-medium">老師這頁說了什麼</span>
                  {transcript && transcript.length > 0 && (
                    <span className="nums text-muted-foreground">
                      {transcript.length} 段
                    </span>
                  )}
                </header>
                <div className="min-h-0 flex-1 overflow-y-auto px-3">
                  <TranscriptList
                    parts={transcript ?? []}
                    loading={transcript === null}
                    failed={transcriptFailed}
                    onRetry={() => setAttempt((old) => old + 1)}
                    hasRecording={ranges.length > 0}
                    onTime={setPlayer}
                    canPlay={canPlay}
                    compact
                  />
                </div>
              </section>
            )
          }
        />
      </div>
      {!mobile && (
        <Filmstrip slides={deck.slides} current={slideIndex} onSelect={go} />
      )}
    </section>
  );

  const tabs: { id: Tab; label: string; badge?: React.ReactNode }[] = [
    { id: "note", label: "筆記" },
    {
      id: "transcript",
      label: "逐字稿",
      badge: transcript?.length ? (
        <span className="nums text-muted-foreground">{transcript.length}</span>
      ) : undefined,
    },
    {
      id: "checks",
      label: "筆記檢查",
      badge: summary ? (
        summary.tone === "warning" ? (
          <Badge tone="warning" className="h-4 px-1">
            {summary.count}
          </Badge>
        ) : (
          <CircleCheck className="size-3.5 text-success" aria-label="已通過" />
        )
      ) : undefined,
    },
  ];

  const notesPane = (
    <section
      aria-label="筆記"
      ref={notesScope}
      style={!mobile && panes.slides ? { width: noteShown } : undefined}
      className={cn(
        "flex min-h-0 min-w-0 flex-col bg-background",
        !mobile && panes.slides ? "shrink-0" : "flex-1",
      )}
    >
      <header
        className={cn(
          "shrink-0 border-b border-hairline px-5",
          !(pinned && editing) && "pt-4",
        )}
      >
        <div
          className={cn(
            "flex items-start gap-3",
            // The bar right above names the page while editing on a phone; the text needs the room.
            pinned && editing && "sr-only",
          )}
        >
          <div className="min-w-0 flex-1">
            <p className="nums text-[0.75rem] text-muted-foreground">
              第 {slideIndex} 頁
            </p>
            <h1 className="mt-0.5 text-[1.0625rem] leading-snug font-semibold text-pretty">
              {current.title}
            </h1>
          </div>
          {status && (hasNote || editing) && (
            <Hint label={status.hint}>
              <Badge tone={status.tone} className="mt-1">
                {status.label}
              </Badge>
            </Hint>
          )}
          {data.editable && note && !editing && (
            <Button
              ref={editButton}
              variant="outline"
              size="sm"
              className="mt-0.5"
              onClick={() => {
                startEditing(note.markdown);
                setTab("note");
              }}
            >
              <Pencil /> 編輯
            </Button>
          )}
          {data.editable &&
            hasNote &&
            !editing &&
            note?.meta.status !== "edited" && (
              <MoreMenu
                label="這頁筆記的更多動作"
                className="mt-0.5 -ml-2"
                actions={[
                  {
                    label: "重新產生這頁筆記",
                    icon: <RotateCw />,
                    disabled: job !== null,
                    onSelect: () => setRegenerating(true),
                  },
                ]}
              />
            )}
        </div>
        {ranges.length > 0 && !editing && (
          <div className="mt-2.5 flex flex-wrap items-center gap-1.5">
            {ranges.map((range) => (
              <Hint
                key={`${range.video}-${range.start}`}
                label={
                  canPlay(range.video)
                    ? "播放老師講這一頁的片段"
                    : "錄影檔不在這裡，只顯示時間"
                }
              >
                <button
                  type="button"
                  disabled={!canPlay(range.video)}
                  onClick={() =>
                    setPlayer({ video: range.video, time: range.start })
                  }
                  className="inline-flex h-6 pointer-coarse:h-9 items-center gap-1.5 rounded-[5px] border border-hairline bg-card px-2 text-[0.75rem] text-muted-foreground outline-none hover:border-foreground/20 hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/30 disabled:cursor-default disabled:hover:border-hairline disabled:hover:text-muted-foreground"
                >
                  {canPlay(range.video) ? (
                    <Play className="size-3 fill-current" aria-hidden />
                  ) : (
                    <Film className="size-3" aria-hidden />
                  )}
                  <span className="nums">
                    {formatTime(range.start)}–{formatTime(range.end)}
                  </span>
                  <span className="max-w-28 truncate">
                    {videoTitle(range.video)}
                  </span>
                </button>
              </Hint>
            ))}
          </div>
        )}
        {editing ? (
          <div
            className={cn(
              "flex h-10 items-center gap-2",
              pinned ? "my-0.5" : "mt-3",
            )}
          >
            <p
              className="flex min-w-0 flex-1 items-center gap-1.5 text-[0.78125rem] text-muted-foreground"
              aria-live="polite"
            >
              {saving || uploading ? (
                <>
                  <LoaderCircle className="size-3.5 animate-spin" aria-hidden />{" "}
                  {saving && uploading
                    ? "等圖片上傳完成再儲存…"
                    : saving
                      ? "儲存中…"
                      : "圖片上傳中…"}
                </>
              ) : dirty ? (
                unkept ? (
                  <span className="text-destructive">
                    {STRINGS["zh-TW"].notBackedUp}
                  </span>
                ) : (
                  "有尚未儲存的修改"
                )
              ) : savedAt ? (
                <>
                  <Check className="size-3.5 text-success" aria-hidden /> 已儲存{" "}
                  {savedAt.toLocaleTimeString("zh-TW", {
                    hour: "2-digit",
                    minute: "2-digit",
                  })}
                </>
              ) : (
                "編輯中"
              )}
            </p>
            <Button
              variant="ghost"
              size="sm"
              disabled={saving}
              onClick={() => (dirty ? setDiscarding(true) : closeEditor())}
            >
              {dirty ? "放棄修改" : "完成"}
            </Button>
            <Hint label="儲存（Ctrl+S）">
              <Button
                size="sm"
                disabled={saving || !dirty}
                onClick={() => void save()}
              >
                儲存
              </Button>
            </Hint>
          </div>
        ) : (
          <div
            role="tablist"
            aria-label="這一頁的內容"
            onKeyDown={tabKeys}
            className="mt-3 -mb-px flex gap-4"
          >
            {tabs
              .filter((item) => data.editable || item.id !== "checks")
              .map((item) => (
                <button
                  key={item.id}
                  type="button"
                  role="tab"
                  id={`tab-${item.id}`}
                  aria-controls="page-content"
                  aria-selected={tab === item.id}
                  tabIndex={tab === item.id ? 0 : -1}
                  onClick={() => setTab(item.id)}
                  className={cn(
                    "flex h-9 pointer-coarse:h-11 items-center gap-1.5 rounded-t-[4px] border-b-2 text-[0.8125rem] outline-none transition-colors focus-visible:text-foreground focus-visible:ring-2 focus-visible:ring-ring/40",
                    tab === item.id
                      ? "border-foreground font-medium text-foreground"
                      : "border-transparent text-muted-foreground hover:text-foreground",
                  )}
                >
                  {item.label}
                  {item.badge}
                </button>
              ))}
          </div>
        )}
      </header>
      {editing && note ? (
        <Suspense fallback={<LoadingState label="開啟編輯器" />}>
          <NoteEditor
            value={draft}
            onChange={change}
            onSave={() => void saveRef.current()}
            source={source}
            playback={playback}
            uploadImage={uploadImage}
            onTime={setPlayer}
            canPlay={canPlay}
          />
        </Suspense>
      ) : (
        <div
          key={slideIndex}
          id="page-content"
          role="tabpanel"
          aria-labelledby={`tab-${tab}`}
          // biome-ignore lint/a11y/noNoninteractiveTabindex: a long note must scroll from the keyboard
          tabIndex={0}
          className="min-h-0 flex-1 overflow-y-auto outline-none focus-visible:ring-2 focus-visible:ring-ring/40 focus-visible:ring-inset"
        >
          <div className="mx-auto max-w-[720px] px-5 py-5 pb-16">
            {tab === "note" ? (
              noteError ? (
                <EmptyState
                  tone="error"
                  icon={CircleAlert}
                  title="讀不到這頁筆記"
                  description={noteError}
                  action={
                    <RetryButton onClick={() => setAttempt((old) => old + 1)} />
                  }
                />
              ) : !note ? (
                <LoadingState label="讀取筆記" />
              ) : hasNote ? (
                <>
                  {job && (
                    <div className="mb-4">
                      <JobCard job={job} onCancel={() => cancel(job.id)} />
                    </div>
                  )}
                  {summary && (
                    <button
                      type="button"
                      onClick={() => setTab("checks")}
                      className={cn(
                        "mb-4 flex w-full items-center gap-2 rounded-[7px] border px-3 py-2 text-left text-[0.78125rem] outline-none transition-colors hover:bg-muted/60 focus-visible:ring-2 focus-visible:ring-ring/30",
                        summary.tone === "warning"
                          ? "border-warning/40 text-foreground"
                          : "border-hairline text-muted-foreground",
                      )}
                    >
                      {summary.tone === "warning" ? (
                        <CircleAlert
                          className="size-3.5 shrink-0 text-warning"
                          aria-hidden
                        />
                      ) : (
                        <CircleCheck
                          className="size-3.5 shrink-0 text-success"
                          aria-hidden
                        />
                      )}
                      <span className="min-w-0 flex-1">
                        筆記檢查：{summary.title}
                      </span>
                      <ChevronRight className="size-3.5 shrink-0" aria-hidden />
                    </button>
                  )}
                  <Markdown
                    markdown={note.markdown}
                    source={source}
                    onTime={setPlayer}
                    canPlay={canPlay}
                  />
                </>
              ) : job && job.kind !== "review" ? (
                <JobCard job={job} onCancel={() => cancel(job.id)} />
              ) : (
                <EmptyState
                  icon={FileText}
                  title="這頁還沒有筆記"
                  action={
                    data.editable && (
                      <>
                        <Button onClick={() => void runOnPage("generate")}>
                          產生這頁筆記
                        </Button>
                        <Button
                          variant="outline"
                          onClick={() => {
                            startEditing(note.markdown);
                          }}
                        >
                          <Pencil /> 自己寫
                        </Button>
                      </>
                    )
                  }
                />
              )
            ) : tab === "transcript" ? (
              <TranscriptList
                parts={transcript ?? []}
                loading={transcript === null}
                failed={transcriptFailed}
                onRetry={() => setAttempt((old) => old + 1)}
                hasRecording={ranges.length > 0}
                onTime={setPlayer}
                canPlay={canPlay}
              />
            ) : (
              <NoteChecks
                view={view}
                hasNote={hasNote}
                edited={note?.meta.status === "edited"}
                busy={job !== null}
                onCheck={() => void runOnPage("review")}
                source={source}
                onTime={setPlayer}
                canPlay={canPlay}
              />
            )}
          </div>
        </div>
      )}
      {data.editable && !editing && (
        <AskSelection
          scope={notesScope}
          onAsk={(text, from) => {
            setSelection({ text, source: from });
            openAgent();
          }}
        />
      )}
    </section>
  );

  const agentPane = (
    <AgentPanel
      data={data}
      courseId={courseId}
      source={source}
      slideLabel={`第 ${slideIndex} 頁 ${current.title}`}
      context={{
        deck: deckId,
        slide: slideIndex,
        ...(selection ? { selection } : {}),
        ...(region ? { region } : {}),
      }}
      onClearSelection={() => setSelection(undefined)}
      onClearRegion={() => setRegion(undefined)}
      onClose={closeAgent}
      onTime={(target) => {
        setPlayer(target);
        if (mobile) setMobilePane("read"); // where the player is
      }}
      canPlay={canPlay}
    />
  );

  const togglePane = (key: keyof Panes) =>
    setPanes((old) => {
      const next = { ...old, [key]: !old[key] };
      return next.slides || next.notes
        ? next
        : { ...next, [key === "slides" ? "notes" : "slides"]: true };
    });

  const actions = !mobile && (
    <div className="mr-1 flex items-center gap-0.5 rounded-[7px] border border-hairline p-0.5">
      {(
        [
          ["slides", "投影片", <PanelLeft key="s" />],
          ["notes", "筆記", <FileText key="n" />],
          ...(data.editable
            ? [["agent", "AI 助教", <MessageCircle key="a" />]]
            : []),
        ] as [keyof Panes, string, React.ReactNode][]
      ).map(([key, label, icon]) => (
        <Hint key={key} label={panes[key] ? `收起${label}` : `打開${label}`}>
          <Button
            variant="ghost"
            size="xs"
            ref={key === "agent" ? agentToggle : undefined}
            aria-pressed={panes[key]}
            onClick={() => togglePane(key)}
            className="aria-pressed:bg-muted"
          >
            {icon}
            <span className="max-lg:sr-only">{label}</span>
          </Button>
        </Hint>
      ))}
    </div>
  );

  return (
    <AppShell crumbs={crumbs} actions={actions} readOnly={!data.editable} fill>
      {mobile && data.editable && (
        <div
          role="tablist"
          aria-label="切換畫面"
          onKeyDown={tabKeys}
          className="flex shrink-0 gap-1 border-b border-hairline px-3 py-1.5"
        >
          {(
            [
              ["read", "閱讀"],
              ["agent", "AI 助教"],
            ] as ["read" | "agent", string][]
          ).map(([key, label]) => (
            <button
              key={key}
              type="button"
              role="tab"
              aria-selected={mobilePane === key}
              tabIndex={mobilePane === key ? 0 : -1}
              onClick={() => setMobilePane(key)}
              className={cn(
                "h-8 flex-1 rounded-[6px] text-[0.8125rem] text-muted-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/40 pointer-coarse:h-10",
                mobilePane === key && "bg-muted font-medium text-foreground",
              )}
            >
              {label}
            </button>
          ))}
        </div>
      )}
      {mobile && mobilePane === "agent" && (
        <h1 className="sr-only">{current.title}</h1>
      )}
      <div className="flex min-h-0 flex-1">
        {mobile ? (
          // Only hidden while the assistant shows: the player keeps its place and an open editor its text.
          <div
            hidden={mobilePane !== "read"}
            className={cn(
              "min-h-0 min-w-0 flex-1",
              mobilePane === "read" ? "flex" : "hidden",
              pinned ? "flex-col" : "[&>section]:basis-1/2",
            )}
          >
            {slidesPane}
            {notesPane}
          </div>
        ) : (
          <>
            {panes.slides && slidesPane}
            {panes.slides && panes.notes && (
              <ResizeHandle
                width={noteShown}
                min={NOTE_W.min}
                max={noteMax}
                defaultWidth={NOTE_W.default}
                edge="left"
                label="調整筆記欄寬度"
                onResize={setNoteShown}
              />
            )}
            {panes.notes && notesPane}
          </>
        )}
        {agentDocked && (
          <ResizeHandle
            width={agentShown}
            min={AGENT_W.min}
            max={agentMax}
            defaultWidth={AGENT_W.default}
            edge="left"
            label="調整助教欄寬度"
            onResize={setAgentWidth}
          />
        )}
        {/* Stays mounted once opened, so closing the panel or resizing the window keeps the conversation. */}
        {agentMounted && (
          <aside
            aria-label="AI 助教"
            hidden={!agentOpen}
            style={agentDocked ? { width: agentShown } : undefined}
            className={cn(
              "min-h-0 flex-col",
              agentOpen && "flex",
              mobile
                ? "flex-1"
                : desktop
                  ? "shrink-0"
                  : "rise-in fixed top-12 right-0 bottom-0 z-30 w-[min(400px,100vw)] border-l border-border shadow-overlay",
            )}
          >
            {agentPane}
          </aside>
        )}
      </div>
      {!pinned && videoPlayer}
      {current.image && (
        <Lightbox
          open={zoomed}
          onOpenChange={setZoomed}
          label={`第 ${slideIndex} 頁`}
          caption={`第 ${slideIndex} 頁 ${current.title}`}
        >
          <img
            src={current.image}
            alt={current.title}
            className="mx-auto max-h-full max-w-full object-contain"
          />
        </Lightbox>
      )}
      <ConfirmDialog
        open={regenerating}
        onClose={() => setRegenerating(false)}
        title="重新產生這頁筆記？"
        description="AI 會再寫一份，現在這份會被換掉。"
        confirm="重新產生"
        onConfirm={regenerate}
      />
      <ConflictDialog
        mine={draft}
        theirs={conflict}
        busy={saving}
        onMine={() => resolveConflict("mine")}
        onTheirs={() => resolveConflict("theirs")}
        onBoth={() => resolveConflict("both")}
        onClose={() => setConflict(undefined)}
      />
      <Dialog open={discarding} onOpenChange={setDiscarding}>
        <DialogContent showClose={false}>
          <DialogTitle>放棄這次的修改？</DialogTitle>
          <DialogDescription>
            筆記會回到上次儲存的樣子，這次的修改不會保留。
          </DialogDescription>
          <div className="flex justify-end gap-2">
            <Button variant="ghost" onClick={() => setDiscarding(false)}>
              繼續編輯
            </Button>
            <Button
              variant="destructive"
              onClick={() => {
                dropDraft();
                setDraft(note?.markdown ?? "");
                setDiscarding(false);
                closeEditor();
              }}
            >
              放棄修改
            </Button>
          </div>
        </DialogContent>
      </Dialog>
      <Dialog
        open={blocker.state === "blocked"}
        onOpenChange={(open) =>
          !open && blocker.state === "blocked" && blocker.reset()
        }
      >
        <DialogContent showClose={false}>
          <DialogTitle>筆記還沒儲存</DialogTitle>
          <DialogDescription>
            {uploading
              ? "還有圖片在上傳。選「儲存並離開」會等上傳完成再儲存；「不儲存」會取消上傳。"
              : "離開這一頁前，要先儲存剛剛的修改嗎？"}
          </DialogDescription>
          <div className="flex flex-wrap justify-end gap-2">
            <Button variant="ghost" onClick={() => blocker.reset?.()}>
              繼續編輯
            </Button>
            <Button
              variant="outline"
              disabled={saving}
              onClick={() => {
                dropDraft();
                // Stops the pending backup from writing the draft again.
                setEditing(false);
                blocker.proceed?.();
              }}
            >
              不儲存
            </Button>
            <Button
              disabled={saving}
              onClick={async () => {
                if (await save()) blocker.proceed?.();
                else blocker.reset?.();
              }}
            >
              儲存並離開
            </Button>
          </div>
        </DialogContent>
      </Dialog>
    </AppShell>
  );
}
