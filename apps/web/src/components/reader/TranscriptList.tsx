import { Captions, CircleAlert } from "lucide-react";
import { EmptyState, LoadingState, RetryButton } from "@/components/ui/states";
import type { Transcript, VideoTime } from "@/lib/types";
import { cn } from "@/lib/utils";
import { formatTime } from "@/lib/video";

export function TranscriptList({
  parts,
  loading,
  failed,
  onRetry,
  hasRecording,
  onTime,
  canPlay,
  compact,
}: {
  parts: (Transcript & { video: string })[];
  loading: boolean;
  failed: boolean;
  onRetry: () => void;
  /** Whether the lecture covers this page at all; explains an empty list. */
  hasRecording: boolean;
  /** Smaller empty state and text, for the strip under the slide. */
  compact?: boolean;
  onTime: (target: VideoTime) => void;
  canPlay: (video: string) => boolean;
}) {
  if (loading)
    return (
      <LoadingState label="讀取逐字稿" className={compact ? "py-6" : "py-12"} />
    );
  if (failed)
    return (
      <EmptyState
        tone="error"
        icon={CircleAlert}
        title="讀不到逐字稿"
        className={compact ? "py-6" : "py-12"}
        action={<RetryButton onClick={onRetry} />}
      />
    );
  if (!parts.length)
    return (
      <EmptyState
        icon={Captions}
        title="這頁沒有逐字稿"
        description={
          hasRecording
            ? "這段錄影還沒轉成文字，或老師沒有說話。"
            : "沒有錄影拍到這一頁。"
        }
        className={compact ? "py-6" : "py-12"}
      />
    );
  return (
    <ol data-select-source="transcript" className="flex flex-col">
      {parts.map((part) => (
        <li
          key={`${part.video}-${part.start}`}
          className="group flex gap-3 border-b border-hairline py-2.5 last:border-0"
        >
          <button
            type="button"
            disabled={!canPlay(part.video)}
            onClick={() => onTime({ video: part.video, time: part.start })}
            aria-label={`從 ${formatTime(part.start)} 播放`}
            className="nums h-6 shrink-0 pointer-coarse:h-10 rounded-[5px] px-1.5 font-mono text-[0.75rem] text-brand outline-none hover:bg-brand-soft focus-visible:ring-2 focus-visible:ring-ring/30 disabled:text-muted-foreground"
          >
            {formatTime(part.start)}
          </button>
          <p
            className={cn(
              "min-w-0 leading-relaxed",
              compact ? "text-[0.8125rem]" : "text-[0.84375rem]",
            )}
          >
            {part.text}
          </p>
        </li>
      ))}
    </ol>
  );
}
