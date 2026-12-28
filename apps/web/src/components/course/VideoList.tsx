import { AudioLines, Captions, Film, Play } from "lucide-react";
import { Link } from "react-router-dom";
import { Button, ButtonLink } from "@/components/ui/button";
import { type MenuAction, MoreMenu } from "@/components/ui/menu";
import { data } from "@/lib/data";
import type { Video } from "@/lib/types";

const duration = (seconds: number) => {
  if (Math.round(seconds) < 60) return `${Math.max(1, Math.round(seconds))} 秒`;
  const minutes = Math.round(seconds / 60);
  const hours = Math.floor(minutes / 60);
  return hours ? `${hours} 小時 ${minutes % 60} 分` : `${minutes} 分鐘`;
};

export function VideoList({
  courseId,
  videos,
  playable,
  onPlay,
  actions,
}: {
  courseId: string;
  videos: Video[];
  playable: (video: Video) => boolean;
  onPlay: (video: Video) => void;
  actions?: (video: Video) => MenuAction[];
}) {
  return (
    <ul className="divide-y divide-hairline overflow-hidden rounded-[10px] border border-border bg-card shadow-edge">
      {videos.map((video) => {
        const Icon = video.kind === "audio" ? AudioLines : Film;
        return (
          <li
            key={video.id}
            className="flex items-center gap-3 py-2 pr-2 pl-4 min-h-12"
          >
            <Icon
              className="size-4 shrink-0 text-muted-foreground"
              aria-hidden
            />
            <div className="min-w-0 flex-1">
              <p className="text-[0.84375rem] font-medium [overflow-wrap:anywhere]">
                {data.mode === "local" &&
                /^rec-[a-f0-9]{32}$/.test(video.id) ? (
                  <Link
                    className="rounded-[4px] text-brand outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring/40"
                    to={`/record/${video.id.slice(4)}`}
                  >
                    {video.title}
                  </Link>
                ) : (
                  video.title
                )}
              </p>
              <p className="nums flex flex-wrap gap-x-3 text-[0.75rem] text-muted-foreground">
                {video.date && <span>{video.date.replaceAll("-", "/")}</span>}
                <span>
                  {video.duration ? duration(video.duration) : "長度不明"}
                </span>
                {video.transcriptStatus && (
                  <span>
                    {video.transcriptStatus === "done"
                      ? "已有逐字稿"
                      : "還沒轉成文字"}
                  </span>
                )}
              </p>
            </div>
            {data.mode === "static" && video.transcriptStatus === "done" && (
              <ButtonLink
                variant="ghost"
                size="sm"
                aria-label={`看「${video.title}」的逐字稿`}
                to={`/c/${encodeURIComponent(courseId)}/v/${encodeURIComponent(video.id)}`}
              >
                <Captions /> 看逐字稿
              </ButtonLink>
            )}
            {playable(video) && (
              <Button
                variant="ghost"
                size="sm"
                aria-label={`播放「${video.title}」`}
                onClick={() => onPlay(video)}
              >
                <Play /> 播放
              </Button>
            )}
            {actions && (
              <MoreMenu
                label={`「${video.title}」的更多動作`}
                actions={actions(video)}
              />
            )}
          </li>
        );
      })}
    </ul>
  );
}
