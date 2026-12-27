import { useLayoutEffect, useMemo, useRef } from "react";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import type { Saved } from "@/lib/adapter";
import { commonLines } from "@/lib/diff";
import { STRINGS, type Strings } from "@/lib/i18n";
import { cn } from "@/lib/utils";

/** Both texts one after the other, for when the user wants to combine them by hand. */
export const bothVersions = (
  mine: string,
  theirs: string,
  heading = STRINGS["zh-TW"].conflict.otherVersion,
) => `${mine.trimEnd()}\n\n---\n\n## ${heading}\n\n${theirs}`;

/** The text was saved somewhere else since this edit began: show both and let the user choose. Closing keeps editing. */
export function ConflictDialog({
  mine,
  theirs,
  busy,
  labels = STRINGS["zh-TW"].conflict,
  onMine,
  onTheirs,
  onBoth,
  onClose,
}: {
  mine: string;
  /** What is saved now; null when it was deleted, undefined when there is no conflict. */
  theirs: Saved | null | undefined;
  busy: boolean;
  labels?: Strings["conflict"];
  onMine: () => void;
  onTheirs: () => void;
  onBoth: () => void;
  onClose: () => void;
}) {
  const saved = theirs?.markdown ?? "";
  const open = theirs !== undefined;
  const [left, right] = useMemo(
    () => (open ? commonLines(mine, saved) : [[], []]),
    [open, mine, saved],
  );
  return (
    <Dialog open={open} onOpenChange={(next) => !next && !busy && onClose()}>
      <DialogContent className="sm:max-w-3xl">
        <div className="grid gap-1.5 pr-8">
          <DialogTitle>{labels.title}</DialogTitle>
          <DialogDescription>
            {theirs === null ? labels.deleted : labels.hint}
          </DialogDescription>
        </div>
        <div className={cn("grid gap-3", theirs && "sm:grid-cols-2")}>
          <Version title={labels.mine} text={mine} common={left} />
          {theirs && (
            <Version title={labels.theirs} text={saved} common={right} />
          )}
        </div>
        <div className="flex flex-wrap justify-end gap-2">
          {theirs && (
            <Button variant="outline" disabled={busy} onClick={onBoth}>
              {labels.useBoth}
            </Button>
          )}
          <Button variant="outline" disabled={busy} onClick={onTheirs}>
            {theirs ? labels.useTheirs : labels.dropMine}
          </Button>
          <Button disabled={busy} onClick={onMine}>
            {labels.useMine}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}

function Version({
  title,
  text,
  common,
}: {
  title: string;
  text: string;
  common: boolean[];
}) {
  const box = useRef<HTMLPreElement>(null);
  // A long note opens where the two versions first differ.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new pair of texts starts over
  useLayoutEffect(() => {
    const first = box.current?.querySelector<HTMLElement>("[data-differs]");
    if (first) box.current?.scrollTo({ top: first.offsetTop - 32 });
  }, [text, common]);
  return (
    <section aria-label={title} className="min-w-0">
      <h3 className="mb-1.5 text-[0.8125rem] font-medium">{title}</h3>
      <pre
        ref={box}
        // biome-ignore lint/a11y/noNoninteractiveTabindex: a long note must scroll from the keyboard
        tabIndex={0}
        className="relative max-h-[16dvh] overflow-y-auto rounded-[7px] border border-border bg-background py-2 font-mono text-[0.75rem] leading-relaxed break-words whitespace-pre-wrap outline-none focus-visible:ring-2 focus-visible:ring-ring/40 sm:h-[44dvh] sm:max-h-none"
      >
        {text.split("\n").map((line, index) => (
          <span
            key={index}
            data-differs={common[index] ? undefined : ""}
            className={cn("block px-3", !common[index] && "bg-warning/20")}
          >
            {line || " "}
          </span>
        ))}
      </pre>
    </section>
  );
}
