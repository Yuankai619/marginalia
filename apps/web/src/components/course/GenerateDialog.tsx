import { useEffect, useRef, useState } from "react";
import {
  type ClaudeState,
  ConnectNotice,
} from "@/components/agent/ConnectDialog";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import type { Deck, JobRequest } from "@/lib/types";
import { useStored } from "@/lib/use-stored";
import { errorMessage } from "@/lib/utils";
import { noteProgress } from "./DeckCard";

export function GenerateDialog({
  open,
  onOpenChange,
  decks,
  hasVideos,
  onStart,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  decks: Deck[];
  hasVideos: boolean;
  onStart: (request: JobRequest) => Promise<unknown>;
}) {
  const [selected, setSelected] = useState<string[]>([]);
  const [review, setReview] = useStored(
    "marginalia:review-after",
    false,
    (value) => typeof value === "boolean",
  );
  const [claude, setClaude] = useState<ClaudeState>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const starting = useRef(false); // a second click can come before the button is drawn disabled
  // Pick the defaults when the dialog opens; later re-renders of the page must not reset the reader's choice.
  // biome-ignore lint/correctness/useExhaustiveDependencies: decks is read once per opening
  useEffect(() => {
    if (!open) return;
    setError(null);
    setClaude(null);
    const unfinished = decks.filter(
      (deck) =>
        !deck.rendered ||
        deck.stale ||
        deck.noteCount === undefined ||
        deck.noteCount < deck.slideCount,
    );
    setSelected((unfinished.length ? unfinished : decks).map(({ id }) => id));
  }, [open]);
  const start = async () => {
    if (starting.current) return;
    starting.current = true;
    setBusy(true);
    setError(null);
    try {
      await onStart({
        kind: "pipeline",
        decks: selected,
        options: review ? { review: true } : {},
      });
      onOpenChange(false);
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      starting.current = false;
      setBusy(false);
    }
  };
  const all = selected.length === decks.length;
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-lg">
        <div className="grid gap-1.5">
          <DialogTitle>產生筆記</DialogTitle>
          <DialogDescription>
            {hasVideos
              ? "錄影會先轉成文字，再逐頁寫筆記。兩小時的錄影大約要半小時以上。"
              : "依投影片內容逐頁寫筆記。"}
            你編輯過的筆記會保留，離開這一頁也會繼續做。
          </DialogDescription>
        </div>
        {open && <ConnectNotice onState={setClaude} />}
        <fieldset className="min-w-0">
          <legend className="sr-only">要產生筆記的投影片</legend>
          <label className="flex items-center gap-2.5 px-3.5 pb-1.5 text-[0.75rem] text-muted-foreground">
            <input
              type="checkbox"
              className="size-3.5 accent-[var(--brand)]"
              checked={all}
              ref={(box) => {
                if (box) box.indeterminate = !all && selected.length > 0;
              }}
              onChange={() => setSelected(all ? [] : decks.map((d) => d.id))}
            />
            全選（已選 {selected.length} 份）
          </label>
          <div className="grid max-h-[min(18rem,35dvh)] gap-0.5 overflow-y-auto rounded-[8px] border border-border p-1">
            {decks.map((deck) => (
              <label
                key={deck.id}
                className="flex cursor-pointer items-center gap-2.5 rounded-[6px] px-2.5 py-2 text-[0.8125rem] hover:bg-muted"
              >
                <input
                  type="checkbox"
                  className="size-3.5 accent-[var(--brand)]"
                  checked={selected.includes(deck.id)}
                  onChange={(event) =>
                    setSelected((old) =>
                      event.target.checked
                        ? [...old, deck.id]
                        : old.filter((id) => id !== deck.id),
                    )
                  }
                />
                <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">
                  {deck.title}
                </span>
                <span className="shrink-0 text-[0.75rem] text-muted-foreground">
                  {noteProgress(deck)}
                </span>
              </label>
            ))}
          </div>
        </fieldset>
        <label className="flex items-start gap-2.5 px-3.5 text-[0.8125rem]">
          <input
            type="checkbox"
            className="mt-0.5 size-3.5 accent-[var(--brand)]"
            checked={review}
            onChange={(event) => setReview(event.target.checked)}
          />
          <span>
            寫完後再檢查一遍
            <span className="block text-[0.75rem] text-muted-foreground">
              核對內容和投影片、逐字稿是否一致，會多用一些 Claude 額度。
            </span>
          </span>
        </label>
        {error && (
          <p role="alert" className="text-[0.8125rem] text-destructive">
            無法開始：{error}
          </p>
        )}
        <div className="flex justify-end gap-2">
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            取消
          </Button>
          <Button
            disabled={!selected.length || busy || claude !== "ready"}
            onClick={() => void start()}
          >
            {busy ? "開始中…" : claude ? "開始產生" : "確認帳號中…"}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
