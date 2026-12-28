import { CircleAlert, Fingerprint, Play } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { useParams } from "react-router-dom";
import { AppShell } from "@/components/AppShell";
import { Button, ButtonLink } from "@/components/ui/button";
import { EmptyState, LoadingState, RetryButton } from "@/components/ui/states";
import type { Job } from "@/lib/types";
import { useTitle } from "@/lib/use-title";
import { errorMessage } from "@/lib/utils";
import { formatTime } from "@/lib/video";
import {
  processAgain,
  type Recording,
  type Result,
  request,
  sessionPath,
} from "./api";
import { EditRecording, EditSpeaker, Suggestion } from "./Edits";

const reasons = {
  overlap: "同時說話",
  short: "語音過短",
  ambiguous: "歸屬不明",
};

function Report({
  recording,
  result,
  update,
}: {
  recording: Recording;
  result: Result;
  update: (v: Result) => void;
}) {
  const audio = useRef<HTMLAudioElement>(null);
  const video = useRef<HTMLVideoElement>(null);
  const [captions, setCaptions] = useState<string>();
  useEffect(() => {
    const speakers = new Map(result.speakers.map((s) => [s.id, s.name]));
    const time = (seconds: number) =>
      new Date(Math.max(0, seconds) * 1000).toISOString().slice(11, 23);
    const cues = result.segments.map((line) => {
      const name = speakers.get(line.speaker ?? "") ?? "不確定";
      const text = `${name}　${line.text}`
        .replaceAll("&", "&amp;")
        .replaceAll("<", "&lt;")
        .replace(/[\r\n]+/g, " ");
      return `${time(line.start)} --> ${time(Math.max(line.end, line.start + 0.01))}\n${text}\n\n`;
    });
    const url = URL.createObjectURL(
      new Blob(["WEBVTT\n\n", ...cues], { type: "text/vtt" }),
    );
    setCaptions(url);
    return () => URL.revokeObjectURL(url);
  }, [result]);
  const [speaker, setSpeaker] = useState("");
  const [limit, setLimit] = useState(150);
  const names = new Map(result.speakers.map((s) => [s.id, s.name]));
  const lines = result.segments.filter(
    (s) => !speaker || (s.speaker ?? "?") === speaker,
  );
  function play(time: number) {
    const node = video.current ?? audio.current;
    if (node) {
      node.currentTime = time;
      void node.play().catch(() => {});
    }
  }
  return (
    <div className="grid items-start gap-8 md:grid-cols-[2fr_3fr]">
      <div className="grid min-w-0 gap-6 md:sticky md:top-16">
        {recording.mediaUrl &&
          (recording.kind === "video" ? (
            <video
              ref={video}
              className="max-h-80 w-full rounded-lg bg-black"
              src={recording.mediaUrl}
              controls
              playsInline
            >
              <track
                src={captions}
                kind="captions"
                label="逐字稿"
                srcLang="zh-TW"
                default
              />
            </video>
          ) : (
            <audio
              ref={audio}
              className="w-full"
              controls
              src={recording.mediaUrl}
            >
              <track
                src={captions}
                kind="captions"
                label="逐字稿"
                srcLang="zh-TW"
                default
              />
            </audio>
          ))}
        <section>
          <h2 className="mb-2 font-semibold">說話者</h2>
          {result.speakers.length === 0 && (
            <p className="text-sm">沒有足夠的單人語音。</p>
          )}
          <ul className="divide-y divide-border border-t border-border">
            {result.speakers.map((s) => (
              <li key={s.id} className="flex items-center gap-2 py-3 text-sm">
                <div className="min-w-0 flex-1">
                  <span className="font-medium break-words">{s.name}</span>
                  {s.role && (
                    <span className="ml-2 break-words">
                      {s.role}
                      {s.roleInferred && "（推測）"}
                    </span>
                  )}
                  {s.match === "automatic" && (
                    <p className="mt-1 text-[0.8125rem] text-brand">
                      聲紋自動辨識
                    </p>
                  )}
                  {s.match === "uncertain" && !s.suggestion && (
                    <p className="mt-1 text-[0.8125rem]">聲紋比對不確定</p>
                  )}
                  {s.match === "manual" && s.voiceprint && (
                    <p className="mt-1 text-[0.8125rem] text-brand">
                      已儲存聲紋
                    </p>
                  )}
                  {(s.suggestion || s.undoConfirmation) && (
                    <Suggestion
                      recording={recording.id}
                      speaker={s}
                      update={update}
                    />
                  )}
                </div>
                <EditSpeaker
                  recording={recording.id}
                  speaker={s}
                  update={update}
                />
              </li>
            ))}
          </ul>
        </section>
      </div>
      <section className="min-w-0">
        <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
          <h2 className="font-semibold">逐字稿</h2>
          <select
            value={speaker}
            aria-label="篩選說話者"
            className="max-w-52 rounded-md border border-border bg-card px-2 py-1 text-sm pointer-coarse:h-11"
            onChange={(e) => {
              setSpeaker(e.target.value);
              setLimit(150);
            }}
          >
            <option value="">全部發言</option>
            {result.speakers.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
            <option value="?">不確定</option>
          </select>
        </div>
        {!lines.length && <p className="py-5 text-sm">沒有符合的發言。</p>}
        <ol className="divide-y divide-hairline border-y border-border">
          {lines.slice(0, limit).map((line) => (
            <li
              className="flex items-start gap-3 py-3"
              key={`${line.start}-${line.end}-${line.text}`}
            >
              <Button
                size="sm"
                variant="ghost"
                className="nums text-brand"
                aria-label={`播放 ${formatTime(line.start)}`}
                onClick={() => play(line.start)}
              >
                <Play />
                {formatTime(line.start)}
              </Button>
              <div className="min-w-0 break-words">
                <p className="my-1 text-[0.8125rem] font-medium">
                  {line.uncertain
                    ? `不確定（${reasons[line.uncertain]}）`
                    : names.get(line.speaker ?? "")}
                </p>
                <p className="text-[0.9375rem] leading-7">{line.text}</p>
              </div>
            </li>
          ))}
        </ol>
        {lines.length > limit && (
          <Button
            className="mt-4"
            variant="outline"
            onClick={() => setLimit(limit + 150)}
          >
            載入更多發言
          </Button>
        )}
      </section>
    </div>
  );
}

export default function Results() {
  const { id = "" } = useParams();
  const [recording, setRecording] = useState<Recording | null>(null);
  const [job, setJob] = useState<Job | null>(null);
  const [result, setResult] = useState<Result | null>(null);
  const [error, setError] = useState("");
  const [version, setVersion] = useState(0);
  useTitle(recording?.title ?? "錄製結果");
  const reload = useCallback(() => setVersion((x) => x + 1), []);
  // biome-ignore lint/correctness/useExhaustiveDependencies: version restarts polling after edits or retries.
  useEffect(() => {
    let alive = true;
    let timer: number | undefined;
    const path = sessionPath(id);
    async function poll() {
      try {
        const current = await request<Recording>(path);
        if (!alive) return;
        setRecording(current);
        if (current.state === "ready") {
          const report = await request<Result>(`${path}/result`);
          if (alive) setResult(report);
        } else if (current.job) {
          const next = await request<Job>(`/jobs/${current.job}`);
          if (alive) setJob(next);
        }
        if (alive && current.state === "processing")
          timer = window.setTimeout(poll, 1800);
      } catch (e) {
        if (alive) setError(errorMessage(e));
      }
    }
    setError("");
    void poll();
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [id, version]);
  async function retry() {
    try {
      setRecording(await processAgain(id));
      reload();
    } catch (e) {
      setError(errorMessage(e));
    }
  }
  return (
    <AppShell
      crumbs={[{ label: "錄製", to: "/record" }, { label: "錄製結果" }]}
      actions={
        <ButtonLink variant="outline" size="sm" to="/voiceprints">
          <Fingerprint />
          聲紋庫
        </ButtonLink>
      }
    >
      <div className="mx-auto grid w-full max-w-5xl gap-7 px-4 py-8 sm:px-6">
        {recording && (
          <header className="flex flex-wrap items-center justify-between gap-3">
            <h1 className="min-w-0 text-2xl font-semibold break-words">
              {recording.title}
            </h1>
            <div className="flex gap-2">
              {recording.state === "ready" && result && (
                <EditRecording recording={recording} reload={reload} />
              )}
              <ButtonLink
                size="sm"
                to={`/c/${encodeURIComponent(recording.course)}`}
              >
                前往課程
              </ButtonLink>
            </div>
          </header>
        )}
        {!recording && !error ? (
          <LoadingState />
        ) : error ? (
          <EmptyState
            tone="error"
            icon={CircleAlert}
            title="讀不到這次錄製"
            description={error}
            action={<RetryButton onClick={reload} />}
          />
        ) : recording?.state === "failed" ? (
          <EmptyState
            tone="error"
            icon={CircleAlert}
            title="這次錄製沒有處理完"
            description={job?.error ?? "處理中斷，錄製檔已保留。"}
            action={
              <div className="flex flex-wrap items-center justify-center gap-4 text-sm">
                <Button onClick={retry}>重新處理</Button>
                {recording.mediaUrl && (
                  <a
                    className="text-brand underline"
                    href={recording.mediaUrl}
                    download
                  >
                    下載原始錄製
                  </a>
                )}
              </div>
            }
          />
        ) : recording?.state === "recording" ? (
          <div className="grid justify-items-start gap-4 text-sm">
            <p>這次錄製還沒有結束，或中途中斷了。</p>
            <ButtonLink to="/record">前往錄製紀錄復原</ButtonLink>
          </div>
        ) : recording?.state === "ready" && result ? (
          <Report recording={recording} result={result} update={setResult} />
        ) : (
          <div role="status" className="grid gap-3 text-sm">
            <p>{job?.message ?? "正在準備錄製檔"}</p>
            <div
              role="progressbar"
              aria-label="處理進度"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.round((job?.progress ?? 0) * 100)}
              className="h-1.5 overflow-hidden rounded-full bg-muted"
            >
              <div
                className="h-full rounded-full bg-brand transition-[width]"
                style={{ width: `${(job?.progress ?? 0) * 100}%` }}
              />
            </div>
            <p>可以先離開，處理完會在錄製紀錄裡。</p>
          </div>
        )}
      </div>
    </AppShell>
  );
}
