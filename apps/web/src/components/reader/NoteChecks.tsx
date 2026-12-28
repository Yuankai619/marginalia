import {
  ChevronRight,
  CircleCheck,
  ClipboardCheck,
  Info,
  Quote,
  Wrench,
} from "lucide-react";
import { useState } from "react";
import { Markdown, type NoteSource } from "@/components/Markdown";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/states";
import {
  checkSummary,
  type Finding,
  REVIEWERS,
  type ReviewView,
  SEVERITY,
} from "@/lib/review";
import type { VideoTime } from "@/lib/types";
import { cn } from "@/lib/utils";

const WHAT =
  "AI 會對照投影片和老師的講解，看內容對不對、好不好懂、有沒有漏掉重點，能改的直接改好。";

type Props = {
  view: ReviewView | null;
  source: NoteSource;
  onTime: (target: VideoTime) => void;
  canPlay: (video: string) => boolean;
};
type CheckProps = Props & {
  /** False on a page without a note: there is nothing to check. */
  hasNote: boolean;
  /** The user wrote this note, so a check reports problems but leaves the text alone. */
  edited: boolean;
  busy: boolean;
  onCheck: () => void;
};

function FindingCard({
  finding,
  muted,
  ...props
}: { finding: Finding; muted?: boolean } & Omit<Props, "view">) {
  const reviewer = REVIEWERS[finding.reviewer] ?? {
    name: finding.reviewer,
    role: "",
  };
  const severity = SEVERITY[finding.severity];
  return (
    <article
      className={cn(
        "rounded-[8px] border bg-card p-3.5 shadow-edge",
        !muted && finding.severity === "high"
          ? "border-destructive/35"
          : "border-border",
      )}
    >
      <header className="flex flex-wrap items-center gap-1.5">
        <span className="text-[0.78125rem] font-medium" title={reviewer.role}>
          {reviewer.name}
        </span>
        {!muted && <Badge tone={severity.tone}>{severity.label}</Badge>}
      </header>
      {finding.quote && (
        <blockquote className="mt-2.5 flex gap-2 rounded-[6px] bg-muted/70 px-2.5 py-2 text-muted-foreground">
          <Quote className="mt-1 size-3 shrink-0 opacity-60" aria-hidden />
          <Markdown
            markdown={finding.quote}
            variant="inline"
            className="text-[0.78125rem] text-muted-foreground"
            {...props}
          />
        </blockquote>
      )}
      <div className="mt-2.5 grid gap-2">
        <Markdown
          markdown={finding.problem}
          variant="inline"
          className="text-[0.8125rem]"
          {...props}
        />
        {finding.fix && (
          <div className="flex gap-2 border-t border-hairline pt-2">
            <Wrench
              className="mt-1 size-3.5 shrink-0 text-muted-foreground"
              aria-label="建議"
            />
            <Markdown
              markdown={finding.fix}
              variant="inline"
              className="text-[0.8125rem] text-muted-foreground"
              {...props}
            />
          </div>
        )}
      </div>
    </article>
  );
}

function Group({
  title,
  hint,
  items,
  defaultOpen,
  muted,
  ...props
}: {
  title: string;
  hint: string;
  items: Finding[];
  defaultOpen: boolean;
  muted?: boolean;
} & Omit<Props, "view">) {
  const [open, setOpen] = useState(defaultOpen);
  if (!items.length) return null;
  return (
    <section>
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="flex w-full items-center gap-1.5 rounded-[6px] px-1 py-1.5 text-left outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring/30"
      >
        <ChevronRight
          className={cn(
            "size-3.5 text-muted-foreground transition-transform",
            open && "rotate-90",
          )}
          aria-hidden
        />
        <span className="text-[0.8125rem] font-medium">{title}</span>
        <span className="text-[0.75rem] text-muted-foreground">{hint}</span>
      </button>
      {open && (
        <div className="mt-2 grid gap-2">
          {items.map((finding, index) => (
            <FindingCard
              key={`${finding.reviewer}-${index}`}
              finding={finding}
              muted={muted}
              {...props}
            />
          ))}
        </div>
      )}
    </section>
  );
}

export function NoteChecks({
  view,
  hasNote,
  edited,
  busy,
  onCheck,
  ...props
}: CheckProps) {
  const check = (label: string) => (
    <Button variant="outline" size="sm" disabled={busy} onClick={onCheck}>
      <ClipboardCheck /> {busy ? "處理中…" : label}
    </Button>
  );
  if (!hasNote)
    return (
      <EmptyState
        icon={ClipboardCheck}
        title="這頁還沒有筆記可以檢查"
        className="py-10"
      />
    );
  if (!view || view.stale)
    return (
      <EmptyState
        icon={ClipboardCheck}
        title={view ? "筆記在上次檢查之後改過了" : "這頁還沒檢查過"}
        description={
          edited
            ? "AI 會對照投影片和老師的講解找出問題。你改過的筆記只會列出意見，不會被動到。"
            : WHAT
        }
        action={check(view ? "重新檢查這頁" : "檢查這頁筆記")}
        className="py-10"
      />
    );
  const summary = checkSummary(view);
  const warning = summary.tone === "warning";
  return (
    <div className="grid gap-4">
      <div
        className={cn(
          "flex items-start gap-2.5 rounded-[8px] border px-3.5 py-3",
          warning
            ? "border-warning/40 bg-warning/8"
            : "border-success/30 bg-success/8",
        )}
      >
        {warning ? (
          <Info className="mt-0.5 size-4 shrink-0 text-warning" aria-hidden />
        ) : (
          <CircleCheck
            className="mt-0.5 size-4 shrink-0 text-success"
            aria-hidden
          />
        )}
        <div className="min-w-0 text-[0.8125rem] leading-relaxed">
          <p className="font-medium">{summary.title}</p>
          <p className="text-[0.75rem] text-muted-foreground">
            {view.reviewedAt &&
              `檢查於 ${new Date(view.reviewedAt).toLocaleString("zh-TW", { dateStyle: "medium", timeStyle: "short" })}`}
            {view.failed.length > 0 && "。下面的意見可能不完整"}
          </p>
        </div>
        <span className="ml-auto">{check("重新檢查")}</span>
      </div>
      {view.open.length > 0 && (
        <div className="grid gap-2">
          {view.open.map((finding, index) => (
            <FindingCard
              key={`${finding.reviewer}-${index}`}
              finding={finding}
              {...props}
            />
          ))}
        </div>
      )}
      <Group
        title={`已自動修正 ${view.fixed.length} 項`}
        hint="筆記已經改好"
        items={view.fixed}
        defaultOpen={false}
        muted
        {...props}
      />
      <Group
        title={`小建議 ${view.suggestions.length} 項`}
        hint="不影響理解，筆記沒有改"
        items={view.suggestions}
        defaultOpen={false}
        {...props}
      />
    </div>
  );
}
