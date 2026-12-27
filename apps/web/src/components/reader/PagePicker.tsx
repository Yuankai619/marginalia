import { ChevronDown } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { slideTitle } from "@/lib/slide-title";
import type { Slide } from "@/lib/types";
import { cn } from "@/lib/utils";

/**「3 / 40」, which opens a list of every page; phones have no filmstrip. */
export function PagePicker({
  slides,
  current,
  onSelect,
}: {
  slides: Slide[];
  current: number;
  onSelect: (index: number) => void;
}) {
  const [open, setOpen] = useState(false);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger
        render={
          <Button variant="ghost" size="sm" className="nums px-1.5">
            {current} / {slides.length}
            <span className="sr-only">，選擇頁面</span>
            <ChevronDown className="size-3" />
          </Button>
        }
      />
      <PopoverContent
        align="end"
        className="flex max-h-[min(26rem,var(--available-height))] w-80 max-w-[calc(100vw-1rem)] flex-col p-1"
      >
        <ol className="grid gap-px">
          {slides.map((slide) => (
            <li key={slide.index}>
              <button
                type="button"
                ref={(node) => {
                  if (node && slide.index === current)
                    node.scrollIntoView({ block: "center" });
                }}
                aria-current={slide.index === current ? "page" : undefined}
                onClick={() => {
                  setOpen(false);
                  onSelect(slide.index);
                }}
                className={cn(
                  "flex w-full items-center gap-2.5 rounded-[5px] px-2 py-1.5 text-left text-[0.8125rem] outline-none hover:bg-muted focus-visible:bg-muted pointer-coarse:py-2",
                  slide.index === current && "bg-brand-soft font-medium",
                )}
              >
                <span className="nums w-6 shrink-0 text-right text-muted-foreground">
                  {slide.index}
                </span>
                {slide.thumb && (
                  <img
                    src={slide.thumb}
                    alt=""
                    loading="lazy"
                    className="aspect-video w-14 shrink-0 rounded-[3px] border border-hairline bg-card object-contain"
                  />
                )}
                <span className="line-clamp-2 min-w-0 flex-1">
                  {slideTitle(slide) || "沒有標題"}
                </span>
              </button>
            </li>
          ))}
        </ol>
      </PopoverContent>
    </Popover>
  );
}
