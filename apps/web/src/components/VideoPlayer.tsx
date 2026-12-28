import {
  ArrowLeftRight,
  Film,
  Maximize2,
  Minimize2,
  RotateCw,
  X,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Hint } from "@/components/ui/tooltip";
import type { Transcript, VideoTime } from "@/lib/types";
import { useStored, useViewportWidth } from "@/lib/use-stored";
import { cn } from "@/lib/utils";
import { floatingPlayer, formatTime } from "@/lib/video";

/** Where playback was, so a player that moves to another part of the page carries on. */
export type PlayerState = { target: VideoTime; time: number; paused: boolean };

/** Lecture player, floating or docked. Reports where it is so the editor can insert the current time. */
export function VideoPlayer({
  target,
  src,
  title,
  onClose,
  onProgress,
  captions,
  docked,
  compact,
  memory,
  inset = 0,
}: {
  captions: Transcript[];
  target: VideoTime;
  src: string;
  title: string;
  onClose: () => void;
  /** Only while someone may insert the current time; the reader re-renders on every report. */
  onProgress?: (at: VideoTime | null) => void;
  /** Phones: part of the page instead of floating over it. */
  docked?: boolean;
  /** Docked above an editor: lower, to leave room for the text. */
  compact?: boolean;
  memory?: React.RefObject<PlayerState | null>;
  /** Width kept free on the right, so the player never covers the assistant's input box. */
  inset?: number;
}) {
  const video = useRef<HTMLVideoElement>(null);
  const [track, setTrack] = useState("");
  const [small, setSmall] = useState(false);
  const { width, canMove } = floatingPlayer(useViewportWidth(), inset, small);
  const [failed, setFailed] = useState(false);
  const [side, setSide] = useStored<"left" | "right">(
    "marginalia:player-side",
    "right",
    (value) => value === "left" || value === "right",
  );
  const [rate, setRate] = useStored(
    "marginalia:player-rate",
    1,
    (value) => typeof value === "number" && value >= 0.25 && value <= 4,
  );
  const [now, setNow] = useState(target.time);
  const reported = useRef(-1);
  useEffect(() => {
    const stamp = (seconds: number) =>
      new Date(seconds * 1000).toISOString().slice(11, 23);
    const text = `WEBVTT\n\n${captions
      .map(
        (part) =>
          `${stamp(part.start)} --> ${stamp(part.end)}\n${part.text.replace(/-->/g, "→")}\n`,
      )
      .join("\n")}`;
    const url = URL.createObjectURL(new Blob([text], { type: "text/vtt" }));
    setTrack(url);
    return () => URL.revokeObjectURL(url);
  }, [captions]);
  const seek = () => {
    const element = video.current;
    if (!element?.readyState) return;
    const last = memory?.current;
    if (last?.target === target) {
      element.currentTime = last.time;
      if (last.paused) return;
    } else element.currentTime = target.time;
    void element.play().catch(() => toast("按播放鍵開始播放"));
  };
  // biome-ignore lint/correctness/useExhaustiveDependencies: `memory` is read, never waited for
  useEffect(seek, [target]);
  useEffect(() => () => onProgress?.(null), [onProgress]);
  const remember = (paused?: boolean) => {
    const element = video.current;
    if (memory && element?.readyState)
      memory.current = {
        target,
        time: element.currentTime,
        paused: paused ?? element.paused,
      };
  };
  return (
    <aside
      aria-label="上課錄影"
      style={
        docked
          ? undefined
          : { width, right: side === "right" ? inset + 16 : undefined }
      }
      className={cn(
        "overflow-hidden bg-card",
        docked
          ? "shrink-0 border-b border-hairline"
          : "rise-in fixed bottom-4 z-40 rounded-[10px] border border-border shadow-overlay",
        !docked && side === "left" && "left-4",
      )}
    >
      <header className="flex h-9 items-center gap-1 border-b border-hairline px-2.5 pointer-coarse:h-11">
        <Film className="size-3.5 shrink-0 text-muted-foreground" aria-hidden />
        <span className="min-w-0 flex-1 truncate pl-1 text-[0.78125rem] font-medium">
          {title}
        </span>
        <span className="nums px-1 text-[0.75rem] text-muted-foreground">
          {formatTime(now)}
        </span>
        {!docked && (
          <>
            {canMove && (
              <Hint label={side === "left" ? "移到右邊" : "移到左邊"}>
                <Button
                  variant="ghost"
                  size="icon-xs"
                  onClick={() => setSide(side === "left" ? "right" : "left")}
                  aria-label={
                    side === "left" ? "播放器移到右邊" : "播放器移到左邊"
                  }
                >
                  <ArrowLeftRight />
                </Button>
              </Hint>
            )}
            <Hint label={small ? "放大" : "縮小"}>
              <Button
                variant="ghost"
                size="icon-xs"
                onClick={() => setSmall(!small)}
                aria-label={small ? "放大播放器" : "縮小播放器"}
              >
                {small ? <Maximize2 /> : <Minimize2 />}
              </Button>
            </Hint>
          </>
        )}
        <Button
          variant="ghost"
          size="icon-xs"
          onClick={onClose}
          aria-label="關閉播放器"
        >
          <X />
        </Button>
      </header>
      <div className="relative">
        {/* biome-ignore lint/a11y/useMediaCaption: captions come from the transcript track below */}
        <video
          ref={video}
          src={src}
          controls
          playsInline
          preload="metadata"
          onLoadedMetadata={(event) => {
            setFailed(false);
            event.currentTarget.defaultPlaybackRate = rate;
            event.currentTarget.playbackRate = rate;
            seek();
          }}
          onRateChange={(event) => {
            // Loading another file resets the speed to the default one.
            const { playbackRate } = event.currentTarget;
            event.currentTarget.defaultPlaybackRate = playbackRate;
            setRate(playbackRate);
          }}
          onPlay={() => remember(false)}
          onPause={() => remember(true)}
          onSeeked={() => remember()}
          onTimeUpdate={(event) => {
            remember();
            // timeupdate fires ~4×/s; the reader only needs whole seconds (timestamps are whole seconds).
            const time = Math.floor(event.currentTarget.currentTime);
            if (time === reported.current) return;
            reported.current = time;
            setNow(time);
            onProgress?.({ video: target.video, time });
          }}
          onError={() => setFailed(true)}
          className={cn(
            "block w-full bg-black",
            "aspect-video",
            docked && (compact ? "max-h-[20dvh]" : "max-h-[40dvh]"),
          )}
        >
          {track && (
            <track
              kind="captions"
              src={track}
              srcLang="zh-TW"
              label="本頁逐字稿"
            />
          )}
        </video>
        {failed && (
          <div
            role="alert"
            className="absolute inset-0 grid place-content-center justify-items-center gap-2 bg-card px-4 text-center text-[0.8125rem]"
          >
            <p className="font-medium">這部錄影無法播放</p>
            <p className="text-[0.75rem] text-muted-foreground">
              檔案可能被移走，或瀏覽器不支援這種格式。
            </p>
            <Button
              variant="outline"
              size="sm"
              onClick={() => {
                setFailed(false);
                video.current?.load();
              }}
            >
              <RotateCw /> 再試一次
            </Button>
          </div>
        )}
      </div>
    </aside>
  );
}
