import { ChevronDown } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { Field } from "@/components/ui/input";
import { data } from "@/lib/data";
import type { Alignment, AlignmentSegment, Deck, Video } from "@/lib/types";
import { cn, errorMessage } from "@/lib/utils";
import { formatTime } from "@/lib/video";

// Dark enough for white page numbers in both themes.
const DECK_TONES = [
  "bg-[oklch(0.5_0.075_185)]",
  "bg-[oklch(0.52_0.1_65)]",
  "bg-[oklch(0.5_0.11_300)]",
  "bg-[oklch(0.5_0.11_250)]",
  "bg-[oklch(0.52_0.13_25)]",
];

/** Which slide was on screen when. Wrong matches make timestamps jump to the wrong moment, so they can be fixed here. */
export function AlignmentView({
  courseId,
  alignment,
  decks,
  videos,
}: {
  courseId: string;
  alignment: Alignment;
  decks: Deck[];
  videos: Video[];
}) {
  const [segments, setSegments] = useState(alignment.segments);
  const [listed, setListed] = useState<string | null>(null);
  const [editing, setEditing] = useState<AlignmentSegment | null>(null);
  const [deckId, setDeckId] = useState("");
  const [slide, setSlide] = useState("1");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => setSegments(alignment.segments), [alignment]);
  const shown = useMemo(
    () => videos.filter((v) => segments.some((s) => s.video === v.id)),
    [videos, segments],
  );
  const deckOf = (id: string | null) => decks.find((deck) => deck.id === id);
  const describe = (segment: AlignmentSegment) =>
    segment.deck
      ? `${deckOf(segment.deck)?.title ?? "已刪除的投影片"}${segment.slide ? ` 第 ${segment.slide} 頁` : ""}`
      : "沒有投影片";
  const span = (segment: AlignmentSegment) =>
    `${formatTime(segment.start)}–${formatTime(segment.end)}`;
  const edit = (segment: AlignmentSegment) => {
    setEditing(segment);
    setDeckId(deckOf(segment.deck)?.id ?? "");
    setSlide(String(segment.slide ?? 1));
    setError(null);
  };
  const pages = deckOf(deckId)?.slideCount ?? 0;
  const save = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!editing) return;
    const page = Number(slide);
    if (deckId && (!Number.isInteger(page) || page < 1 || page > pages)) {
      setError(`請輸入 1 到 ${pages} 的頁碼`);
      return;
    }
    setBusy(true);
    try {
      const next = await data.updateSegment(courseId, {
        ...editing,
        deck: deckId || null,
        slide: deckId ? page : null,
        manual: true,
      });
      setSegments(next.segments);
      setEditing(null);
      toast.success("已更新對應的投影片");
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setBusy(false);
    }
  };
  if (!shown.length) return null;
  return (
    <details className="group rounded-[10px] border border-border bg-card shadow-edge">
      <summary className="flex min-h-11 cursor-pointer list-none flex-wrap items-center gap-x-2 rounded-[10px] px-4 py-3 text-[0.84375rem] font-medium outline-none focus-visible:ring-2 focus-visible:ring-ring">
        <ChevronDown
          className="size-4 -rotate-90 text-muted-foreground transition-transform group-open:rotate-0"
          aria-hidden
        />
        錄影和投影片的對應
        <span className="text-[0.75rem] font-normal text-muted-foreground">
          {data.editable
            ? "時間點跳錯地方時，在這裡修正"
            : "每段時間畫面上的投影片"}
        </span>
      </summary>
      <div className="grid gap-5 border-t border-hairline px-4 py-4">
        {shown.map((video) => {
          const parts = segments.filter((s) => s.video === video.id);
          const open = listed === video.id;
          return (
            <div key={video.id}>
              <div className="mb-1.5 flex items-center justify-between gap-2">
                <p className="min-w-0 text-[0.78125rem] font-medium [overflow-wrap:anywhere]">
                  {video.title}
                </p>
                <Button
                  variant="ghost"
                  size="xs"
                  aria-expanded={open}
                  onClick={() => setListed(open ? null : video.id)}
                >
                  {open ? "收起清單" : "列出每一段"}
                </Button>
              </div>
              {/* A picture of the list below; the list is what keyboards and screen readers use. */}
              <div
                aria-hidden
                className="flex h-8 overflow-hidden rounded-[6px] bg-muted"
              >
                {parts.map((segment) => (
                  <button
                    key={`${segment.start}-${segment.end}`}
                    type="button"
                    tabIndex={-1}
                    title={`${span(segment)} ${describe(segment)}`}
                    disabled={!data.editable}
                    onClick={() => edit(segment)}
                    style={{
                      flexGrow: Math.max(1, segment.end - segment.start),
                    }}
                    className={cn(
                      "min-w-1 basis-0 overflow-hidden border-r border-background/70 text-[0.75rem] text-white hover:brightness-110 disabled:cursor-default",
                      segment.deck &&
                        DECK_TONES[
                          Math.max(
                            0,
                            decks.findIndex((d) => d.id === segment.deck),
                          ) % DECK_TONES.length
                        ],
                    )}
                  >
                    {segment.end - segment.start > 120 && segment.slide
                      ? segment.slide
                      : ""}
                  </button>
                ))}
              </div>
              {open && (
                <ul className="mt-2 max-h-80 divide-y divide-hairline overflow-y-auto rounded-[8px] border border-border">
                  {parts.map((segment) => (
                    <li
                      key={`${segment.start}-${segment.end}`}
                      className="flex items-center gap-3 px-3 py-1.5 text-[0.8125rem]"
                    >
                      <span className="nums shrink-0 text-muted-foreground">
                        {span(segment)}
                      </span>
                      <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">
                        {describe(segment)}
                        {segment.manual && "（已修正）"}
                      </span>
                      {data.editable && (
                        <Button
                          variant="ghost"
                          size="xs"
                          aria-label={`修正 ${span(segment)} 的投影片`}
                          onClick={() => edit(segment)}
                        >
                          修正
                        </Button>
                      )}
                    </li>
                  ))}
                </ul>
              )}
            </div>
          );
        })}
      </div>
      <Dialog
        open={editing !== null}
        onOpenChange={(open) => !open && setEditing(null)}
      >
        <DialogContent>
          <form onSubmit={save} className="grid gap-4">
            <div className="grid gap-1.5">
              <DialogTitle>這段時間畫面上是哪一頁？</DialogTitle>
              <DialogDescription>
                {editing &&
                  `${videos.find((v) => v.id === editing.video)?.title ?? editing.video} ${span(editing)}`}
              </DialogDescription>
            </div>
            <label className="grid gap-1.5 text-[0.78125rem] font-medium">
              投影片
              <select
                value={deckId}
                onChange={(event) => setDeckId(event.target.value)}
                className="h-9 min-w-0 rounded-[6px] border border-border bg-background px-2 text-[0.875rem] font-normal outline-none pointer-coarse:h-11 focus-visible:border-foreground/40 focus-visible:ring-2 focus-visible:ring-ring/30"
              >
                <option value="">沒有投影片</option>
                {decks.map((deck) => (
                  <option key={deck.id} value={deck.id}>
                    {deck.title}
                  </option>
                ))}
              </select>
            </label>
            {deckId && (
              <Field
                label={`頁碼（共 ${pages} 頁）`}
                type="number"
                inputMode="numeric"
                min={1}
                max={pages}
                value={slide}
                onChange={(event) => setSlide(event.target.value)}
                className="w-32"
              />
            )}
            {error && (
              <p role="alert" className="text-[0.8125rem] text-destructive">
                {error}
              </p>
            )}
            <div className="flex justify-end gap-2">
              <Button
                type="button"
                variant="ghost"
                onClick={() => setEditing(null)}
              >
                取消
              </Button>
              <Button type="submit" disabled={busy}>
                儲存
              </Button>
            </div>
          </form>
        </DialogContent>
      </Dialog>
    </details>
  );
}
