import {
  Check,
  CircleAlert,
  CircleCheck,
  LoaderCircle,
  RotateCw,
  X,
} from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import {
  elapsed,
  jobDetail,
  jobFinished,
  jobPhases,
  jobTitle,
} from "@/lib/job-view";
import type { Job } from "@/lib/types";
import { cn, errorMessage } from "@/lib/utils";

/** The exam pages come in two languages; everything else uses these. */
export type JobLabels = {
  title: (job: Job) => string;
  cancel: string;
  retry: string;
  close: string;
  cancelled: string;
  startFailed: string;
};
const LABELS: JobLabels = {
  title: jobTitle,
  cancel: "取消",
  retry: "再試一次",
  close: "關閉這則訊息",
  cancelled: "已經完成的部分都還在，再試一次就會接著做。",
  startFailed: "無法開始",
};

/** One background job: what it is doing, for how long, and what to do when it stops. */
export function JobCard({
  job,
  onCancel,
  onRetry,
  onDismiss,
  labels = LABELS,
  children,
}: {
  job: Job;
  onCancel: () => Promise<void>;
  onRetry?: () => Promise<void>;
  onDismiss?: () => void;
  labels?: JobLabels;
  children?: React.ReactNode;
}) {
  const [now, setNow] = useState(Date.now);
  const [busy, setBusy] = useState(false);
  const active = !jobFinished(job);
  const done = job.state === "done";
  const stopped = job.state === "failed" || job.state === "cancelled";
  useEffect(() => {
    if (!active) return;
    const timer = setInterval(() => setNow(Date.now()), 20_000);
    return () => clearInterval(timer);
  }, [active]);
  const act = async (action: () => Promise<void>, failed: string) => {
    setBusy(true);
    try {
      await action();
    } catch (error) {
      toast.error(failed, { description: errorMessage(error) });
    } finally {
      setBusy(false);
    }
  };
  const percent = Math.round(job.progress * 100);
  const cancelling = active && job.message.startsWith("取消中");
  const title = labels.title(job);
  const phases = done ? [] : jobPhases(job);
  const time = active && job.state === "running" ? elapsed(job, now) : "";
  return (
    <section
      aria-label={title}
      className={cn(
        "rounded-[10px] border bg-card p-4 shadow-edge",
        job.state === "failed" ? "border-destructive/40" : "border-border",
      )}
    >
      <div className="flex items-start gap-2.5">
        {done ? (
          <CircleCheck
            className="mt-0.5 size-4 shrink-0 text-success"
            aria-hidden
          />
        ) : stopped ? (
          <CircleAlert
            className={cn(
              "mt-0.5 size-4 shrink-0",
              job.state === "failed"
                ? "text-destructive"
                : "text-muted-foreground",
            )}
            aria-hidden
          />
        ) : (
          <LoaderCircle
            className="mt-0.5 size-4 shrink-0 animate-spin text-brand"
            aria-hidden
          />
        )}
        <div className="min-w-0 flex-1">
          {/* Only the state is announced; a live percentage would talk over the reader. */}
          <p role="status" className="text-[0.84375rem] font-medium">
            {title}
          </p>
          {!done && (
            <p className="mt-0.5 text-[0.78125rem] leading-relaxed text-muted-foreground [overflow-wrap:anywhere]">
              {job.state === "cancelled"
                ? labels.cancelled
                : job.state === "failed"
                  ? job.error || job.message
                  : jobDetail(job)}
            </p>
          )}
        </div>
        {active && (
          <span className="nums shrink-0 pt-px text-right text-[0.78125rem] text-muted-foreground">
            {percent}%{time && <span className="block">{time}</span>}
          </span>
        )}
        {active && (
          <Button
            variant="outline"
            size="sm"
            disabled={busy || cancelling}
            onClick={() => void act(onCancel, "取消失敗")}
          >
            {labels.cancel}
          </Button>
        )}
        {stopped && onRetry && (
          <Button
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() => void act(onRetry, labels.startFailed)}
          >
            <RotateCw /> {labels.retry}
          </Button>
        )}
        {!active && onDismiss && (
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={labels.close}
            onClick={onDismiss}
          >
            <X />
          </Button>
        )}
      </div>
      {active && (
        <div
          role="progressbar"
          aria-label={title}
          aria-valuenow={percent}
          aria-valuemin={0}
          aria-valuemax={100}
          className="mt-3 h-1 overflow-hidden rounded-full bg-muted"
        >
          <div
            className="h-full rounded-full bg-brand transition-[width] duration-500"
            style={{ width: `${Math.max(2, percent)}%` }}
          />
        </div>
      )}
      {phases.length > 0 && (
        <ol className="mt-3 flex flex-wrap gap-x-4 gap-y-1 text-[0.75rem]">
          {phases.map((phase) => (
            <li
              key={phase.id}
              aria-current={phase.state === "running" ? "step" : undefined}
              className={cn(
                "inline-flex items-center gap-1 text-muted-foreground",
                phase.state === "running" && "font-medium text-foreground",
                phase.state === "failed" &&
                  job.state === "failed" &&
                  "font-medium text-destructive",
              )}
            >
              {phase.state === "done" && (
                <Check className="size-3 text-success" aria-hidden />
              )}
              {phase.label}
              {phase.state === "done" && (
                <span className="sr-only">（完成）</span>
              )}
            </li>
          ))}
        </ol>
      )}
      {done && children}
    </section>
  );
}
