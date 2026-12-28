import { AudioLines, Mic, Monitor, Square } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useBlocker } from "react-router-dom";
import { Button } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm";
import type { Course } from "@/lib/types";
import { cn, errorMessage } from "@/lib/utils";
import { formatTime } from "@/lib/video";
import { prepare, record, type Source } from "./capture";

export const field =
  "w-full min-w-0 rounded-[6px] border border-border bg-background px-3 h-9 pointer-coarse:h-11 text-[0.875rem] font-normal text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/40";

function Meter({ node, label }: { node?: AnalyserNode; label: string }) {
  const [level, setLevel] = useState(0);
  const [audible, setAudible] = useState(false);
  useEffect(() => {
    if (!node) return;
    const values = new Float32Array(node.fftSize);
    let last = -Infinity;
    const timer = setInterval(() => {
      node.getFloatTimeDomainData(values);
      const rms = Math.sqrt(
        values.reduce((sum, v) => sum + v * v, 0) / values.length,
      );
      if (rms > 0.003) last = performance.now();
      setLevel(Math.min(100, Math.round(180 * Math.sqrt(rms))));
      setAudible(performance.now() - last < 1800);
    }, 120);
    return () => clearInterval(timer);
  }, [node]);
  return (
    <div className="grid grid-cols-[5rem_1fr_6rem] items-center gap-3 text-[0.8125rem]">
      <span>{label}</span>
      <meter
        aria-label={label}
        min={0}
        max={100}
        value={level}
        className="h-4 w-full accent-brand"
      />
      <span className="text-right">
        {!node ? "未分享音訊" : audible ? "收到聲音" : "未偵測到聲音"}
      </span>
    </div>
  );
}

function Preview({ source }: { source: Source }) {
  const video = useRef<HTMLVideoElement>(null);
  useEffect(() => {
    if (video.current && source.display)
      video.current.srcObject = source.display;
  }, [source]);
  return (
    <div className="grid gap-3">
      {source.display && (
        <video
          ref={video}
          className="aspect-video max-h-44 w-full rounded-md bg-black"
          autoPlay
          muted
          playsInline
        />
      )}
      <Meter node={source.microphone} label="麥克風" />
      {source.display && <Meter node={source.system} label="共享聲音" />}
    </div>
  );
}

export function Recorder({
  courses,
  initial,
  onFinish,
  onRefresh,
}: {
  courses: Course[];
  initial: string;
  onFinish: (id: string) => void;
  onRefresh: () => void;
}) {
  const [title, setTitle] = useState("");
  const [course, setCourse] = useState(initial);
  const [screen, setScreen] = useState(false);
  const [source, setSource] = useState<Source | null>(null);
  const [allowSilent, setAllowSilent] = useState(false);
  const [busy, setBusy] = useState(false);
  const [started, setStarted] = useState(0);
  const [elapsed, setElapsed] = useState(0);
  const [status, setStatus] = useState("");
  const [error, setError] = useState("");
  const [warning, setWarning] = useState("");
  useEffect(() => {
    if (!started || !warning) return;
    const pageTitle = document.title;
    document.title = warning;
    return () => {
      document.title = pageTitle;
    };
  }, [started, warning]);
  const active = useRef(false);
  const mounted = useRef(false);
  const blocker = useBlocker(() => active.current);
  useEffect(() => {
    mounted.current = true;
    const warn = (e: BeforeUnloadEvent) => {
      if (active.current) {
        e.preventDefault();
        e.returnValue = true;
      }
    };
    window.addEventListener("beforeunload", warn);
    return () => {
      mounted.current = false;
      window.removeEventListener("beforeunload", warn);
    };
  }, []);
  useEffect(
    () => () => {
      source?.close();
    },
    [source],
  );
  useEffect(() => {
    if (!started) return;
    const timer = setInterval(
      () => setElapsed((performance.now() - started) / 1000),
      500,
    );
    return () => clearInterval(timer);
  }, [started]);
  async function connect() {
    setBusy(true);
    setError("");
    setAllowSilent(false);
    setWarning("");
    try {
      const next = await prepare(
        screen,
        () => {
          setSource(null);
          setError("音訊或畫面分享已停止，請重新選擇。");
        },
        setWarning,
      );
      if (!mounted.current) next.close();
      else setSource(next);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  async function begin() {
    if (!source) return;
    active.current = true;
    setBusy(true);
    setError("");
    setElapsed(0);
    setStatus("正在錄製");
    try {
      const saved = await record(
        source,
        course,
        title,
        () => setStarted(performance.now()),
        setStatus,
        () => {
          setStarted(0);
          setStatus("儲存最後一段…");
        },
      );
      active.current = false;
      if (mounted.current) onFinish(saved.id);
    } catch (e) {
      setError(errorMessage(e));
      onRefresh();
    } finally {
      active.current = false;
      source.close();
      setStarted(0);
      setBusy(false);
      setSource(null);
    }
  }
  return (
    <section className="grid min-w-0 content-start gap-5">
      <ConfirmDialog
        open={blocker.state === "blocked"}
        onClose={() => blocker.reset?.()}
        onDone={() => {}}
        title="離開會中斷錄製"
        description="已儲存的分段可以稍後復原。"
        confirm="中斷並離開"
        cancel="繼續錄製"
        danger
        onConfirm={() => blocker.proceed?.()}
      />
      <h1 className="text-2xl font-semibold">
        {started ? "錄製中" : "新增錄製"}
      </h1>
      <div className="grid gap-5 rounded-[10px] border border-border bg-card p-5 shadow-edge">
        {!started && (
          <>
            <div className="grid grid-cols-2 gap-2">
              {[false, true].map((video) => (
                <Button
                  key={String(video)}
                  size="lg"
                  disabled={busy}
                  variant="outline"
                  aria-pressed={screen === video}
                  className={cn(
                    screen === video && "border-brand bg-brand-soft text-brand",
                  )}
                  onClick={() => {
                    if (video !== screen) {
                      setScreen(video);
                      setSource(null);
                      setError("");
                    }
                  }}
                >
                  {video ? (
                    <>
                      <Monitor />
                      畫面與聲音
                    </>
                  ) : (
                    <>
                      <Mic />
                      只錄麥克風
                    </>
                  )}
                </Button>
              ))}
            </div>
            <label className="grid gap-1.5 text-[0.8125rem] font-medium">
              存入課程
              <select
                className={field}
                value={course}
                onChange={(e) => setCourse(e.target.value)}
                disabled={busy}
              >
                <option value="">開始時建立新課程</option>
                {courses.map((c) => (
                  <option key={c.id} value={c.id}>
                    {c.title}
                  </option>
                ))}
              </select>
            </label>
            <label className="grid gap-1.5 text-[0.8125rem] font-medium">
              {course ? "錄製名稱" : "課程與錄製名稱"}
              <input
                value={title}
                disabled={busy}
                maxLength={120}
                onChange={(e) => setTitle(e.target.value)}
                className={field}
                placeholder="留空會用錄製日期與時間"
              />
            </label>
          </>
        )}
        {source && <Preview source={source} />}
        {!started && screen && (
          <p className="text-[0.8125rem] leading-6">
            分享時選會議所在的分頁，並勾選「分享分頁音訊」。macOS 或 Firefox
            收不到聲音時，改用 Chrome 或 Edge。
          </p>
        )}
        {!started && source?.display && !source.system && (
          <label className="flex items-start gap-2 text-sm">
            <input
              type="checkbox"
              className="mt-1"
              checked={allowSilent}
              onChange={(e) => setAllowSilent(e.target.checked)}
            />
            確認只錄畫面與麥克風，沒有共享聲音
          </label>
        )}
        {warning && (
          <p role="alert" className="text-sm text-destructive">
            {warning}
          </p>
        )}
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}
        {started ? (
          <div className="flex flex-wrap items-center justify-between gap-3 border-t border-hairline pt-4">
            <div>
              <p className="nums text-2xl font-semibold">
                {formatTime(elapsed)}
              </p>
              <p className="text-[0.8125rem]" role="status">
                {status}
              </p>
            </div>
            <Button
              variant="destructive"
              size="lg"
              onClick={() => {
                if (source?.recorder.state === "recording")
                  source.recorder.stop();
              }}
            >
              <Square />
              停止並儲存
            </Button>
          </div>
        ) : (
          <div className="grid gap-3">
            <p className="text-[0.8125rem]">
              錄製前請先取得所有參與者同意。
              {source
                ? "請試說一句，確認收到聲音。"
                : "測試沒問題就能開始錄製。"}
            </p>
            {source ? (
              <div className="flex flex-wrap justify-end gap-2">
                <Button
                  variant="outline"
                  disabled={busy}
                  onClick={() => setSource(null)}
                >
                  關閉預覽
                </Button>
                <Button
                  disabled={busy || (screen && !source.system && !allowSilent)}
                  onClick={begin}
                >
                  <AudioLines />
                  {busy ? status : "開始錄製"}
                </Button>
              </div>
            ) : (
              <Button size="lg" disabled={busy} onClick={connect}>
                {busy
                  ? "正在連接…"
                  : screen
                    ? "分享畫面並測試音訊"
                    : "測試麥克風"}
              </Button>
            )}
          </div>
        )}
      </div>
    </section>
  );
}
