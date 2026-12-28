import { useEffect, useRef } from "react";
import { slideName, slideTitle } from "@/lib/slide-title";
import type { Slide } from "@/lib/types";
import { cn } from "@/lib/utils";

export function Filmstrip({
  slides,
  current,
  onSelect,
}: {
  slides: Slide[];
  current: number;
  onSelect: (index: number) => void;
}) {
  const list = useRef<HTMLOListElement>(null);
  const shown = useRef(false);
  useEffect(() => {
    const item = list.current?.querySelector<HTMLElement>(
      `[data-index="${current}"]`,
    );
    item?.scrollIntoView({
      block: "nearest",
      inline: shown.current ? "nearest" : "center",
      behavior: shown.current ? "smooth" : "instant",
    });
    shown.current = true;
    // One tab stop for the whole strip; the arrow keys turn pages and focus follows.
    if (list.current?.contains(document.activeElement))
      item?.querySelector("button")?.focus({ preventScroll: true });
  }, [current]);
  return (
    <nav
      aria-label="投影片縮圖"
      className="shrink-0 border-t border-hairline bg-sidebar"
    >
      <ol
        ref={list}
        className="flex gap-2 overflow-x-auto px-3 py-2.5 [scrollbar-width:thin]"
      >
        {slides.map((slide) => {
          const active = slide.index === current;
          return (
            <li key={slide.index} data-index={slide.index} className="shrink-0">
              <button
                type="button"
                tabIndex={active ? 0 : -1}
                onClick={() => onSelect(slide.index)}
                aria-current={active ? "page" : undefined}
                title={slideName(slide)}
                className={cn(
                  "group block w-[104px] rounded-[6px] p-1 text-left outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring/40",
                  active ? "bg-brand-soft" : "hover:bg-muted",
                )}
              >
                <span
                  className={cn(
                    "relative block aspect-video overflow-hidden rounded-[3px] border bg-card",
                    active ? "border-brand" : "border-hairline",
                  )}
                >
                  {slide.thumb && (
                    <img
                      src={slide.thumb}
                      alt=""
                      loading="lazy"
                      className="size-full object-contain"
                    />
                  )}
                </span>
                <span className="mt-1 flex items-center gap-1 px-0.5 text-[0.75rem] leading-4">
                  <span
                    className={cn(
                      "nums shrink-0",
                      active
                        ? "font-semibold text-brand"
                        : "text-muted-foreground",
                    )}
                  >
                    {slide.index}
                  </span>
                  <span className="min-w-0 truncate text-muted-foreground">
                    {slideTitle(slide)}
                  </span>
                </span>
              </button>
            </li>
          );
        })}
      </ol>
    </nav>
  );
}
