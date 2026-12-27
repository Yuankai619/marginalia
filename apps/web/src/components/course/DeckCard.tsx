import { Presentation } from "lucide-react";
import { useState } from "react";
import { Link } from "react-router-dom";
import { type MenuAction, MoreMenu } from "@/components/ui/menu";
import { fileUrl } from "@/lib/assets";
import type { Deck } from "@/lib/types";

/** How far a deck is, in words: pages before notes exist, then how many pages have one. */
export function noteProgress(deck: Deck) {
  if (!deck.slideCount) return "尚未處理";
  if (deck.stale) return "檔案換過，還沒重新轉換";
  if (!deck.noteCount) return `${deck.slideCount} 頁`;
  return deck.noteCount >= deck.slideCount
    ? `${deck.slideCount} 頁，筆記已完成`
    : `${deck.slideCount} 頁，${deck.noteCount} 頁有筆記`;
}

export function DeckCard({
  courseId,
  deck,
  lastSlide,
  version,
  actions,
}: {
  courseId: string;
  deck: Deck;
  /** The page this reader was on last time; the card opens there. */
  lastSlide?: number;
  /** Changes after a job, so a preview that did not exist yet is asked for again. */
  version: number;
  actions?: MenuAction[];
}) {
  const [broken, setBroken] = useState<number | null>(null);
  const last =
    lastSlide && lastSlide <= deck.slideCount && lastSlide > 1 ? lastSlide : 1;
  return (
    <div className="group relative flex h-full flex-col overflow-hidden rounded-[10px] border border-border bg-card shadow-edge transition-[border-color,box-shadow] focus-within:border-foreground/20 hover:border-foreground/20 hover:shadow-floating">
      <Link
        to={`/c/${encodeURIComponent(courseId)}/d/${encodeURIComponent(deck.id)}/${last}`}
        className="flex flex-1 flex-col rounded-[10px] outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset"
      >
        <div className="aspect-video overflow-hidden border-b border-hairline bg-muted">
          {broken !== version && deck.rendered !== false ? (
            <img
              src={`${fileUrl(courseId, "generated", "decks", deck.id, "thumbs", "001.webp")}${version ? `?v=${version}` : ""}`}
              alt=""
              loading="lazy"
              onError={() => setBroken(version)}
              className="size-full object-contain"
            />
          ) : (
            <div className="grid size-full place-items-center text-muted-foreground">
              <Presentation className="size-6" strokeWidth={1.5} aria-hidden />
            </div>
          )}
        </div>
        <div className="flex flex-1 flex-col gap-1 p-3.5">
          <h3
            title={deck.title}
            className="line-clamp-2 text-[0.875rem] font-medium leading-snug [overflow-wrap:anywhere]"
          >
            {deck.title}
          </h3>
          <p className="mt-auto flex flex-wrap gap-x-3 pt-1 text-[0.75rem] text-muted-foreground">
            <span>{noteProgress(deck)}</span>
            {last > 1 && <span>上次讀到第 {last} 頁</span>}
          </p>
        </div>
      </Link>
      {actions && (
        <MoreMenu
          label={`「${deck.title}」的更多動作`}
          actions={actions}
          className="absolute top-1.5 right-1.5 pointer-coarse:size-8 border border-border bg-card text-foreground"
        />
      )}
    </div>
  );
}
