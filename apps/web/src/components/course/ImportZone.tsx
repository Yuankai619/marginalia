import { CircleAlert, FileUp, FolderSearch, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useBlocker } from "react-router-dom";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm";
import { data } from "@/lib/data";
import type { CourseDetail, UploadResult } from "@/lib/types";
import { cn, errorMessage } from "@/lib/utils";

const ACCEPT =
  ".pptx,.ppt,.pdf,.odp,.key,.mp4,.mkv,.mov,.webm,.m4v,.m4a,.mp3,.wav,.zip";
const stem = (name: string) => name.replace(/\.[^.]+$/, "").toLowerCase();

/** Drop target and file picker for a course's material, with real upload progress. */
export function ImportZone({
  courseId,
  course,
  onImported,
}: {
  courseId: string;
  course: CourseDetail;
  onImported: () => Promise<void>;
}) {
  const [over, setOver] = useState(false);
  /** Fraction sent; 1 while the server is unpacking; null when idle. */
  const [sent, setSent] = useState<number | null>(null);
  const [scanning, setScanning] = useState(false);
  /** What went wrong and the step to do again; the steps before it are done and must not be repeated. */
  const [failed, setFailed] = useState<{
    message: string;
    retry: () => Promise<void>;
  } | null>(null);
  const [rejected, setRejected] = useState<{ name: string; reason: string }[]>(
    [],
  );
  const [repeated, setRepeated] = useState<{
    files: File[];
    names: string[];
  } | null>(null);
  const picker = useRef<HTMLInputElement>(null);
  const abort = useRef<AbortController | null>(null);
  const uploading = sent !== null;
  const busy = uploading || scanning;
  // Leaving would cut the upload off halfway.
  const blocker = useBlocker(uploading);
  useEffect(() => {
    if (!uploading) return;
    const warn = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [uploading]);
  useEffect(() => () => abort.current?.abort(), []);

  const upload = async (files: File[]) => {
    if (!files.length || abort.current) return;
    const controller = new AbortController();
    abort.current = controller;
    setFailed(null);
    setRejected([]);
    setSent(0);
    try {
      const result = await data.upload(
        courseId,
        files,
        setSent,
        controller.signal,
      );
      setRejected(result.rejected ?? []);
      report(result);
      if (result.scanFailed)
        setFailed({
          message: "檔案已經存好，但整理時出了問題，還沒有出現在課程裡。",
          retry: scan,
        });
      else await show();
    } catch (error) {
      if (!controller.signal.aborted)
        setFailed({
          message: `沒有匯入：${errorMessage(error)}`,
          retry: () => upload(files),
        });
    } finally {
      abort.current = null;
      setSent(null);
    }
  };
  const report = ({ saved, unchanged = [] }: UploadResult) => {
    const same = unchanged.length
      ? `${unchanged.length} 個檔案課程裡已經有了，沒有重複加入`
      : undefined;
    if (saved.length)
      toast.success(`已匯入 ${saved.length} 個檔案`, { description: same });
    else if (same) toast(same);
  };
  /** The files are safe whatever happens here: only reading the page again is left to repeat. */
  const show = async () => {
    try {
      await onImported();
      setFailed(null);
    } catch (error) {
      setFailed({
        message: `檔案已經匯入，但畫面沒有更新：${errorMessage(error)}`,
        retry: show,
      });
    }
  };
  const choose = (files: File[]) => {
    const have = new Set(
      [...course.decks, ...course.videos].map((item) =>
        item.title.toLowerCase(),
      ),
    );
    const names = files
      .filter((f) => have.has(stem(f.name)))
      .map((f) => f.name);
    if (names.length) setRepeated({ files, names });
    else void upload(files);
  };
  const scan = async () => {
    setScanning(true);
    try {
      await data.scan(courseId);
      await show();
      toast.success("已重新掃描資料夾");
    } catch (error) {
      setFailed({ message: `掃描失敗：${errorMessage(error)}`, retry: scan });
    } finally {
      setScanning(false);
    }
  };
  const percent = Math.floor((sent ?? 0) * 100);
  return (
    <section
      aria-label="加入教材"
      onDragOver={(event) => {
        event.preventDefault();
        if (!busy) setOver(true);
      }}
      onDragLeave={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null))
          setOver(false);
      }}
      onDrop={(event) => {
        event.preventDefault();
        setOver(false);
        if (!busy) choose(Array.from(event.dataTransfer.files));
      }}
      className={cn(
        "grid gap-3 rounded-[10px] border border-dashed px-4 py-3.5 transition-colors",
        over ? "border-brand bg-brand-soft" : "border-foreground/25",
      )}
    >
      <div className="flex flex-wrap items-center gap-x-4 gap-y-3">
        <FileUp className="size-5 shrink-0 text-muted-foreground" aria-hidden />
        <div className="min-w-0 flex-1 basis-52">
          <p role="status" className="text-[0.8125rem] font-medium">
            {uploading
              ? percent < 100
                ? "正在上傳"
                : "正在整理檔案"
              : "加入投影片或錄影"}
          </p>
          <p className="text-[0.75rem] text-muted-foreground">
            {uploading
              ? percent < 100
                ? `已傳 ${percent}%，請先不要關閉這一頁`
                : "檔案都傳完了，馬上就好"
              : "可以拖放到這裡：PowerPoint、PDF、影片、錄音或 ZIP"}
          </p>
        </div>
        <div className="flex gap-1.5">
          {uploading ? (
            // Once all of it is out, the server takes it in whatever happens here.
            percent < 100 && (
              <Button
                variant="outline"
                size="sm"
                onClick={() => abort.current?.abort()}
              >
                取消上傳
              </Button>
            )
          ) : (
            <>
              <Button
                variant="outline"
                size="sm"
                disabled={busy}
                onClick={() => picker.current?.click()}
              >
                選擇檔案
              </Button>
              <Button
                variant="ghost"
                size="sm"
                disabled={busy}
                title="直接把檔案放進課程資料夾時，用這個讓它們出現"
                onClick={() => void scan()}
              >
                <FolderSearch /> {scanning ? "掃描中…" : "重新掃描資料夾"}
              </Button>
            </>
          )}
          <input
            ref={picker}
            type="file"
            multiple
            hidden
            tabIndex={-1}
            aria-label="選擇教材檔案"
            accept={ACCEPT}
            onChange={(event) => {
              choose(Array.from(event.target.files ?? []));
              event.target.value = "";
            }}
          />
        </div>
      </div>
      {uploading && (
        <div
          role="progressbar"
          aria-label="上傳進度"
          aria-valuenow={percent}
          aria-valuemin={0}
          aria-valuemax={100}
          className="h-1 overflow-hidden rounded-full bg-muted"
        >
          <div
            className="h-full rounded-full bg-brand transition-[width]"
            style={{ width: `${Math.max(2, percent)}%` }}
          />
        </div>
      )}
      {failed && (
        <div
          role="alert"
          className="flex flex-wrap items-center gap-2 text-[0.8125rem] text-destructive"
        >
          <CircleAlert className="size-4 shrink-0" aria-hidden />
          <span className="min-w-0 flex-1">{failed.message}</span>
          <Button
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() => void failed.retry()}
          >
            再試一次
          </Button>
        </div>
      )}
      {rejected.length > 0 && (
        <div
          role="alert"
          className="flex items-start gap-2 rounded-[8px] bg-warning/10 px-3 py-2 text-[0.8125rem]"
        >
          <CircleAlert
            className="mt-0.5 size-4 shrink-0 text-warning"
            aria-hidden
          />
          <div className="min-w-0 flex-1">
            <p className="font-medium">{rejected.length} 個檔案沒有匯入</p>
            <ul>
              {rejected.map((file) => (
                <li key={file.name} className="[overflow-wrap:anywhere]">
                  {file.name}：{file.reason}
                </li>
              ))}
            </ul>
          </div>
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label="關閉這則訊息"
            onClick={() => setRejected([])}
          >
            <X />
          </Button>
        </div>
      )}
      <ConfirmDialog
        open={repeated !== null}
        onClose={() => setRepeated(null)}
        title="這門課已經有同名的檔案"
        description={`${repeated?.names.join("、")}。內容一樣的檔案不會重複加入；內容不同會多出一份，原本的筆記不會跟著過去。`}
        confirm="仍然匯入"
        cancel="不匯入"
        onConfirm={() => void upload(repeated?.files ?? [])}
      />
      <ConfirmDialog
        open={blocker.state === "blocked"}
        onClose={() => blocker.state === "blocked" && blocker.reset()}
        onDone={() => undefined}
        title="檔案還在上傳"
        description="現在離開，這次上傳的檔案都不會匯入。"
        confirm="停止上傳並離開"
        cancel="留在這一頁"
        danger
        onConfirm={() => blocker.proceed?.()}
      />
    </section>
  );
}
