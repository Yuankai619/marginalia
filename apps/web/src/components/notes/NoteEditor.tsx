import {
  defaultKeymap,
  history,
  historyKeymap,
  indentWithTab,
  isolateHistory,
  redo,
} from "@codemirror/commands";
import { markdown } from "@codemirror/lang-markdown";
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
import {
  Decoration,
  EditorView,
  keymap,
  MatchDecorator,
  placeholder,
  ViewPlugin,
  type ViewUpdate,
} from "@codemirror/view";
import { tags } from "@lezer/highlight";
import {
  Bold,
  ChevronDown,
  Clock,
  Columns2,
  Eye,
  Heading2,
  Highlighter,
  ImagePlus,
  List,
  ListOrdered,
  MessageSquareWarning,
  PenLine,
  Presentation,
  Table,
  Workflow,
} from "lucide-react";
import {
  useDeferredValue,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { toast } from "sonner";
import { Markdown, type NoteSource } from "@/components/Markdown";
import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Segmented } from "@/components/ui/segmented";
import { Hint } from "@/components/ui/tooltip";
import { IMAGE_FORMATS, uploadPlaceholder } from "@/lib/assets";
import { type Originals, rememberOriginal, withoutUploads } from "@/lib/drafts";
import { ALERTS, type AlertKind } from "@/lib/remark-notes";
import type { VideoTime } from "@/lib/types";
import { cn, errorMessage } from "@/lib/utils";
import { timestampLabel, timestampLink } from "@/lib/video";

import {
  composed,
  fillEnded,
  fillPlaceholder,
  keepPlaceholdersWhole,
  wholePlaceholders,
} from "./upload-placeholders";

const IMAGE_MIME = new Set(Object.values(IMAGE_FORMATS));
const imageFiles = (list: FileList | undefined | null) =>
  Array.from(list ?? []).filter((file) => file.type.startsWith("image/"));

const highlightMarks = new MatchDecorator({
  regexp: /==[^=\n]+==/g,
  decoration: Decoration.mark({ class: "cm-note-mark" }),
});
const highlightPlugin = ViewPlugin.define(
  (view) => ({
    decorations: highlightMarks.createDeco(view),
    update(update: ViewUpdate) {
      this.decorations = highlightMarks.updateDeco(update, this.decorations);
    },
  }),
  { decorations: (plugin) => plugin.decorations },
);

const noteHighlight = HighlightStyle.define([
  { tag: tags.heading, fontWeight: "650", color: "var(--foreground)" },
  { tag: tags.strong, fontWeight: "650" },
  { tag: tags.emphasis, fontStyle: "italic" },
  { tag: [tags.link, tags.url], color: "var(--brand)" },
  {
    tag: [tags.processingInstruction, tags.monospace],
    color: "var(--muted-foreground)",
    fontFamily: "var(--font-mono)",
  },
  { tag: tags.quote, color: "var(--muted-foreground)" },
  { tag: tags.meta, color: "var(--muted-foreground)" },
]);

const editorTheme = EditorView.theme({
  "&": {
    height: "100%",
    fontSize: "14px",
    backgroundColor: "transparent",
    color: "var(--foreground)",
  },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": {
    fontFamily: "var(--font-mono)",
    lineHeight: "1.75",
    padding: "12px 0",
  },
  ".cm-content": { padding: "0 16px", caretColor: "var(--foreground)" },
  ".cm-line": { padding: "0" },
  ".cm-cursor": { borderLeftColor: "var(--foreground)" },
  "&.cm-focused .cm-selectionBackground, .cm-selectionBackground, ::selection":
    {
      backgroundColor: "var(--brand-soft) !important",
    },
  ".cm-placeholder": { color: "var(--muted-foreground)" },
  ".cm-note-mark, .cm-note-mark *": { color: "var(--foreground)" },
  ".cm-note-mark": { backgroundColor: "var(--mark)", borderRadius: "2px" },
});

const LEAVE_HINT = "Tab 會縮排。要離開編輯器，先按 Esc 再按 Tab。";
/** Said the first time someone presses Tab, who may have meant to move on to the next button. */
function tellHowToLeave() {
  try {
    if (!localStorage.getItem("marginalia:tab-hint")) {
      localStorage.setItem("marginalia:tab-hint", "1");
      toast(LEAVE_HINT);
    }
  } catch {}
  return false;
}

type Insert = (text: string, select?: [number, number]) => void;
/** A slide the editor can insert as `![title](slide:<deck>/<index>)` (exam handouts). */
export type SlidePick = {
  deck: string;
  deckTitle: string;
  index: number;
  title: string;
  thumb?: string;
};

function SlidePicker({
  slides,
  label,
  filterLabel,
  onPick,
}: {
  slides: SlidePick[];
  label: string;
  filterLabel: string;
  onPick: (slide: SlidePick) => void;
}) {
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState(false);
  const needle = query.trim().toLowerCase();
  const shown = slides
    .filter(
      (slide) =>
        !needle ||
        `${slide.deckTitle} ${slide.index} ${slide.title}`
          .toLowerCase()
          .includes(needle),
    )
    .slice(0, 80);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <Hint label={label}>
        <PopoverTrigger
          aria-label={label}
          onMouseDown={(event) => event.preventDefault()}
          className="flex h-7 items-center gap-0.5 rounded-[5px] px-1.5 text-foreground/75 outline-none hover:bg-muted hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/30 aria-expanded:bg-muted"
        >
          <Presentation className="size-3.5" />
          <ChevronDown className="size-3 text-muted-foreground" />
        </PopoverTrigger>
      </Hint>
      <PopoverContent align="start" className="w-80 p-1.5">
        <input
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          placeholder={filterLabel}
          aria-label={filterLabel}
          className="mb-1 h-8 w-full rounded-[5px] border border-border bg-background px-2 text-[0.78125rem] outline-none focus-visible:border-foreground/40"
        />
        <ul className="max-h-72 overflow-y-auto">
          {shown.map((slide) => (
            <li key={`${slide.deck}/${slide.index}`}>
              <button
                type="button"
                onClick={() => {
                  onPick(slide);
                  setOpen(false);
                }}
                className="flex w-full items-center gap-2 rounded-[5px] p-1 text-left text-[0.75rem] hover:bg-muted"
              >
                {slide.thumb ? (
                  <img
                    src={slide.thumb}
                    alt=""
                    loading="lazy"
                    className="aspect-video w-14 shrink-0 rounded-[3px] border border-hairline object-cover"
                  />
                ) : (
                  <span className="aspect-video w-14 shrink-0 rounded-[3px] bg-muted" />
                )}
                <span className="min-w-0 flex-1">
                  <span className="block truncate font-medium">
                    {slide.title || slide.index}
                  </span>
                  <span className="block truncate text-muted-foreground">
                    {slide.deckTitle}，第 {slide.index} 頁
                  </span>
                </span>
              </button>
            </li>
          ))}
        </ul>
      </PopoverContent>
    </Popover>
  );
}

/** Markdown source editor with a live preview rendered by the same component the reader uses. */
export function NoteEditor({
  value,
  originals,
  onChange,
  onSave,
  source,
  playback,
  uploadImage,
  onTime,
  canPlay,
  slides,
  slideLabels = { insert: "插入投影片截圖", filter: "搜尋投影片標題" },
  placeholderText = "用 Markdown 寫這一頁的筆記…",
}: {
  value: string;
  /** The text each upload placeholder replaced (a paste can replace a selection). Filled in here before the placeholder
   * is reported, so a draft is never stored with one. */
  originals: Originals;
  onChange: (value: string) => void;
  onSave: () => void;
  source: NoteSource;
  /** Where the lecture player is right now, for「插入目前時間」; undefined hides the button (no player). */
  playback?: VideoTime | null;
  uploadImage: (file: File, signal: AbortSignal) => Promise<string>;
  onTime?: (target: VideoTime) => void;
  canPlay?: (video: string) => boolean;
  /** Slides the toolbar can insert as images; without it the button is hidden. */
  slides?: SlidePick[];
  slideLabels?: { insert: string; filter: string };
  placeholderText?: string;
}) {
  const host = useRef<HTMLDivElement>(null);
  const frame = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const picker = useRef<HTMLInputElement>(null);
  // Uploads belong to one editor instance: destroying it aborts them, so a late reply never edits another note.
  // Made in the mount effect: StrictMode mounts twice, and the first cleanup's aborted controller must not stay.
  const uploads = useRef<AbortController | null>(null);
  // What takes the place of a placeholder whose upload ended: undo, redo or a paste can bring one back after that.
  const ended = useRef(new Map<string, string>());
  // Where each batch of files being inserted goes on; follows the text as it changes.
  const places = useRef(new Set<{ at: number | null }>());
  const latest = useRef({ onChange, onSave, uploadImage });
  latest.current = { onChange, onSave, uploadImage };
  const [wide, setWide] = useState(false);
  const [layout, setLayout] = useState<"split" | "edit" | "preview">("split");
  const preview = useDeferredValue(value);
  const shown = wide ? layout : layout === "split" ? "edit" : layout;

  useLayoutEffect(() => {
    const node = frame.current;
    if (!node) return;
    const observer = new ResizeObserver(([entry]) =>
      setWide(entry.contentRect.width >= 720),
    );
    observer.observe(node);
    return () => observer.disconnect();
  }, []);

  const upload = async (files: File[]) => {
    const editor = view.current;
    if (!editor) return;
    // Behind the image before it, wherever the user is writing by then and also when that image was undone.
    const next: { at: number | null } = { at: null };
    places.current.add(next);
    for (const [index, file] of files.entries()) {
      if (!IMAGE_MIME.has(file.type)) {
        toast.error("只能插入 png、jpg、webp 或 svg 圖片");
        continue;
      }
      const marker = uploadPlaceholder(file.name);
      const { from, to } = wholePlaceholders(
        editor.state,
        originals,
        next.at === null
          ? editor.state.selection.main
          : { from: next.at, to: next.at },
      );
      const { main } = editor.state.selection;
      const follows = next.at === null || (main.empty && main.head === next.at);
      rememberOriginal(originals, marker, editor.state.sliceDoc(from, to));
      editor.dispatch({
        changes: { from, to, insert: marker },
        selection: follows ? { anchor: from + marker.length } : undefined,
        annotations: isolateHistory.of("full"),
      });
      next.at = from + marker.length;
      const finish = async (
        text: string,
        caption?: { at: number; length: number },
      ) => {
        await composed(editor);
        if (view.current !== editor) return;
        ended.current.set(marker, text);
        next.at = fillPlaceholder(editor, marker, text, caption) ?? next.at;
      };
      try {
        const signal = uploads.current?.signal ?? AbortSignal.abort();
        const path = await latest.current.uploadImage(file, signal);
        if (view.current !== editor) return; // cleanup already put the original text back
        // Brackets, parentheses and newlines in a file name would break the inserted ![caption](path).
        const caption =
          file.name
            .replace(/\.[^.]+$/, "")
            .replace(/[[\]()\\\r\n]+/g, " ")
            .trim() || "圖片";
        const image = `![${caption}](${path})`;
        // The caption is selected to be typed over, except where the next file goes in.
        await finish(
          image,
          index === files.length - 1
            ? { at: 2, length: caption.length }
            : undefined,
        );
      } catch (error) {
        if (view.current !== editor) return;
        await finish(originals.get(marker) ?? "");
        toast.error("圖片上傳失敗", { description: errorMessage(error) });
      }
    }
    places.current.delete(next);
    if (view.current === editor) editor.focus();
  };
  const uploadRef = useRef(upload);
  uploadRef.current = upload;

  // biome-ignore lint/correctness/useExhaustiveDependencies: the editor owns the document after mount
  useEffect(() => {
    if (!host.current) return;
    const editor = new EditorView({
      parent: host.current,
      state: EditorState.create({
        doc: value,
        extensions: [
          history(),
          keymap.of([
            {
              key: "Mod-s",
              preventDefault: true,
              run: () => {
                latest.current.onSave();
                return true;
              },
            },
            { key: "Mod-b", run: (v) => wrap(v, "**", "粗體") },
            {
              key: "Mod-Shift-h",
              run: (v) => wrap(v, "==", "重點"),
            },
            ...defaultKeymap,
            ...historyKeymap,
            { key: "Mod-Shift-z", run: redo, preventDefault: true },
            { key: "Tab", run: tellHowToLeave },
            indentWithTab,
          ]),
          markdown(),
          syntaxHighlighting(noteHighlight),
          highlightPlugin,
          EditorView.lineWrapping,
          editorTheme,
          placeholder(placeholderText),
          EditorView.contentAttributes.of({
            "aria-label": "筆記內容（Markdown）",
            "aria-description": LEAVE_HINT,
            spellcheck: "false",
          }),
          keepPlaceholdersWhole(originals),
          EditorView.updateListener.of((update) => {
            if (!update.docChanged) return;
            for (const next of places.current)
              if (next.at !== null) next.at = update.changes.mapPos(next.at, 1);
            latest.current.onChange(update.state.doc.toString());
            queueMicrotask(async () => {
              if (update.view.composing) await composed(update.view);
              if (view.current === update.view)
                fillEnded(update.view, ended.current);
            });
          }),
          EditorView.domEventHandlers({
            paste: (event) => {
              const files = imageFiles(event.clipboardData?.files);
              if (!files.length) return false;
              event.preventDefault();
              void uploadRef.current(files);
              return true;
            },
            drop: (event, v) => {
              const files = imageFiles(event.dataTransfer?.files);
              if (!files.length) return false;
              event.preventDefault();
              const at = v.posAtCoords({ x: event.clientX, y: event.clientY });
              if (at !== null) v.dispatch({ selection: { anchor: at } });
              void uploadRef.current(files);
              return true;
            },
          }),
        ],
      }),
    });
    view.current = editor;
    const controller = new AbortController();
    uploads.current = controller;
    editor.focus();
    return () => {
      // The editor goes away (pane collapsed, layout change, leaving the note) while images upload: those uploads
      // are cancelled, so put back what each placeholder replaced and hand the cleaned draft to the reader.
      const text = editor.state.doc.toString();
      const doc = withoutUploads(text, originals);
      originals.clear();
      ended.current.clear();
      places.current.clear();
      if (doc !== text) {
        latest.current.onChange(doc);
        toast("圖片上傳已取消", {
          description: "編輯畫面關掉了，請重新貼上圖片。",
        });
      }
      controller.abort();
      editor.destroy();
      view.current = null;
    };
  }, []);

  // Follow drafts changed outside the editor (e.g. another editor instance cancelling its uploads while the layout
  // swaps one editor for another). Typing round-trips through onChange, so this is a no-op then.
  useEffect(() => {
    const editor = view.current;
    if (!editor || editor.state.doc.toString() === value) return;
    editor.dispatch({
      changes: { from: 0, to: editor.state.doc.length, insert: value },
    });
  }, [value]);

  const insert: Insert = (text, select) => {
    const editor = view.current;
    if (!editor) return;
    const { from, to } = editor.state.selection.main;
    editor.dispatch({
      changes: { from, to, insert: text },
      selection: select
        ? { anchor: from + select[0], head: from + select[1] }
        : { anchor: from + text.length },
      scrollIntoView: true,
    });
    editor.focus();
  };
  const block = (text: string, select?: [number, number]) => {
    const editor = view.current;
    if (!editor) return;
    const line = editor.state.doc.lineAt(editor.state.selection.main.from);
    const before = line.text.trim() ? "\n\n" : line.from === 0 ? "" : "\n";
    insert(
      `${before}${text}\n`,
      select && [select[0] + before.length, select[1] + before.length],
    );
  };
  const prefixLines = (prefix: (index: number) => string) => {
    const editor = view.current;
    if (!editor) return;
    const { from, to } = editor.state.selection.main;
    const first = editor.state.doc.lineAt(from).number;
    const last = editor.state.doc.lineAt(to).number;
    const changes = [];
    for (let n = first; n <= last; n++)
      changes.push({
        from: editor.state.doc.line(n).from,
        insert: prefix(n - first),
      });
    editor.dispatch({ changes });
    editor.focus();
  };

  const tool = (
    label: string,
    icon: React.ReactNode,
    run: () => void,
    shortcut?: string,
  ) => (
    <Hint label={shortcut ? `${label}（${shortcut}）` : label}>
      <Button
        variant="ghost"
        size="icon-sm"
        aria-label={label}
        onMouseDown={(event) => event.preventDefault()}
        onClick={run}
      >
        {icon}
      </Button>
    </Hint>
  );
  const mod = /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘" : "Ctrl+";

  return (
    <div ref={frame} className="flex min-h-0 flex-1 flex-col">
      <div
        role="toolbar"
        aria-label="格式工具"
        className="flex shrink-0 items-start gap-1 border-b border-hairline px-2 py-1"
      >
        {/* Phones scroll the tools sideways: wrapped, they would take the room the text needs. */}
        <div className="flex min-w-0 flex-1 flex-wrap items-center gap-0.5 max-md:flex-nowrap max-md:overflow-x-auto max-md:[&>*]:shrink-0">
          {tool(
            "粗體",
            <Bold />,
            () => view.current && wrap(view.current, "**", "粗體"),
            `${mod}B`,
          )}
          {tool(
            "螢光筆重點",
            <Highlighter />,
            () => view.current && wrap(view.current, "==", "重點"),
            `${mod}Shift+H`,
          )}
          {tool("小標題", <Heading2 />, () => prefixLines(() => "## "))}
          {tool("列點", <List />, () => prefixLines(() => "- "))}
          {tool("編號清單", <ListOrdered />, () =>
            prefixLines((i) => `${i + 1}. `),
          )}
          <Popover>
            <Hint label="提示框">
              <PopoverTrigger
                aria-label="提示框"
                onMouseDown={(event) => event.preventDefault()}
                className="flex h-7 items-center gap-0.5 rounded-[5px] px-1.5 text-foreground/75 outline-none hover:bg-muted hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/30 aria-expanded:bg-muted"
              >
                <MessageSquareWarning className="size-3.5" />
                <ChevronDown className="size-3 text-muted-foreground" />
              </PopoverTrigger>
            </Hint>
            <PopoverContent align="start" className="w-44 p-1">
              {(Object.keys(ALERTS) as AlertKind[]).map((kind) => (
                <button
                  key={kind}
                  type="button"
                  onClick={() => {
                    const head = `> [!${kind.toUpperCase()}]\n> `;
                    block(`${head}內容`, [head.length, head.length + 2]);
                  }}
                  className="flex h-8 w-full items-center gap-2 rounded-[5px] px-2 text-left text-[0.78125rem] hover:bg-muted"
                >
                  <span
                    aria-hidden
                    className="size-2 rounded-full"
                    style={{ background: `var(--alert-${kind})` }}
                  />
                  {ALERTS[kind]}
                </button>
              ))}
            </PopoverContent>
          </Popover>
          {tool("表格", <Table />, () =>
            block("| 項目 | 說明 |\n| --- | --- |\n| 內容 | 內容 |", [2, 4]),
          )}
          {tool("流程圖（mermaid）", <Workflow />, () =>
            block('```mermaid\nflowchart LR\n  A["開始"] --> B["結束"]\n```'),
          )}
          <Hint label="插入圖片（也可以直接貼上或拖進來）">
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label="插入圖片"
              onMouseDown={(event) => event.preventDefault()}
              onClick={() => picker.current?.click()}
            >
              <ImagePlus />
            </Button>
          </Hint>
          <input
            ref={picker}
            type="file"
            hidden
            tabIndex={-1}
            accept={Object.keys(IMAGE_FORMATS)
              .map((type) => `.${type}`)
              .join(",")}
            onChange={(event) => {
              const files = Array.from(event.target.files ?? []);
              event.target.value = "";
              if (files.length) void upload(files);
            }}
          />
          {slides && slides.length > 0 && (
            <SlidePicker
              slides={slides}
              label={slideLabels.insert}
              filterLabel={slideLabels.filter}
              onPick={(slide) => {
                const caption = (
                  slide.title || `${slide.deckTitle} ${slide.index}`
                )
                  .replace(/[[\]()\\\r\n]+/g, " ")
                  .trim();
                block(`![${caption}](slide:${slide.deck}/${slide.index})`);
              }}
            />
          )}
          {playback !== undefined && (
            <>
              <span aria-hidden className="mx-1 h-4 w-px bg-hairline" />
              <Hint
                label={
                  playback
                    ? "把錄影目前播放到的時間插進筆記"
                    : "先播放錄影，就能插入目前時間"
                }
              >
                <Button
                  variant="ghost"
                  size="sm"
                  disabled={!playback}
                  onMouseDown={(event) => event.preventDefault()}
                  onClick={() =>
                    playback && insert(`${timestampLink(playback)} `)
                  }
                  className="disabled:pointer-events-auto"
                >
                  <Clock />{" "}
                  {playback
                    ? `插入 ${timestampLabel(playback.time)}`
                    : "插入目前時間"}
                </Button>
              </Hint>
            </>
          )}
        </div>
        <Segmented
          title="編輯畫面"
          className="shrink-0"
          options={[
            { id: "edit", label: "編輯", icon: <PenLine /> },
            ...(wide
              ? [{ id: "split" as const, label: "並排", icon: <Columns2 /> }]
              : []),
            { id: "preview", label: "預覽", icon: <Eye /> },
          ]}
          value={shown}
          onChange={setLayout}
        />
      </div>
      <div
        className={cn(
          "grid min-h-0 flex-1",
          shown === "split" && "grid-cols-2 divide-x divide-hairline",
        )}
      >
        <div
          ref={host}
          className={cn(
            "min-h-0 overflow-hidden bg-card",
            shown === "preview" && "hidden",
          )}
        />
        {shown !== "edit" && (
          <section
            className="min-h-0 overflow-y-auto px-5 py-4"
            aria-label="預覽"
          >
            {preview.trim() ? (
              <Markdown
                markdown={preview}
                source={source}
                onTime={onTime}
                canPlay={canPlay}
              />
            ) : (
              <p className="text-[0.8125rem] text-muted-foreground">
                開始輸入後，這裡會即時顯示筆記的樣子。
              </p>
            )}
          </section>
        )}
      </div>
    </div>
  );
}

/** Surrounds the selection (or `fallback`) with `mark` on both sides, e.g. `**` or `==`. */
function wrap(view: EditorView, mark: string, fallback: string) {
  const { from, to } = view.state.selection.main;
  const selected = view.state.sliceDoc(from, to) || fallback;
  view.dispatch({
    changes: { from, to, insert: `${mark}${selected}${mark}` },
    selection: {
      anchor: from + mark.length,
      head: from + mark.length + selected.length,
    },
  });
  view.focus();
  return true;
}
