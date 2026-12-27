import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { Field } from "@/components/ui/input";
import { RetryButton } from "@/components/ui/states";
import { HttpError } from "@/lib/adapter";
import { data } from "@/lib/data";
import type { CourseDetail, ExportInfo, JobRequest } from "@/lib/types";
import { errorMessage } from "@/lib/utils";
import { DownloadSite } from "./DownloadSite";

/** Same rule as the server (site_export.BASE): plain folder names between slashes. */
const BASE = /^\/(?:[A-Za-z0-9._~-]+\/)*$/;
/** 「/notes」, 「notes/」 and a pasted full address all mean the same folder. */
const folder = (value: string) => {
  const path = value.trim().replace(/^https?:\/\/[^/]+/i, "");
  return `/${path.replace(/^\/+|\/+$/g, "")}/`.replace("//", "/");
};

export function ExportDialog({
  open,
  onClose,
  course,
  onStart,
}: {
  open: boolean;
  onClose: () => void;
  course: CourseDetail;
  onStart: (request: JobRequest) => Promise<unknown>;
}) {
  const [base, setBase] = useState("");
  const [urls, setUrls] = useState<Record<string, string>>({});
  const [info, setInfo] = useState<ExportInfo | null>(null);
  const [infoError, setInfoError] = useState<string | null>(null);
  /** What the user took out: "transcripts", "speakerNotes", "edited", "editedSections" or an exam as "exam:<id>". */
  const [without, setWithout] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const courseId = course.info.id;
  const look = () => {
    setInfoError(null);
    data
      .exportInfo(courseId)
      .then(setInfo, (reason) => setInfoError(errorMessage(reason)));
  };
  // biome-ignore lint/correctness/useExhaustiveDependencies: start from the saved addresses once per opening
  useEffect(() => {
    if (!open) return;
    setUrls(course.info.videoUrls ?? {});
    setError(null);
    setInfo(null);
    setWithout([]);
    look();
  }, [open]);
  const badUrl = (value?: string) =>
    value?.trim() && !/^https:\/\/[^\s/]+\.[^\s]+$/i.test(value.trim())
      ? "請貼上 https:// 開頭的網址"
      : null;
  // The course's settings can still hold the address of a video that was deleted or moved; only the ones listed count.
  const videos = info?.contents.videos ?? [];
  const badBase = BASE.test(folder(base))
    ? null
    : "只能用英文字母、數字和 - _ . 組成的路徑";
  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    if (busy || !info || badBase || videos.some(({ id }) => badUrl(urls[id])))
      return;
    setBusy(true);
    setError(null);
    try {
      const videoUrls = Object.fromEntries(
        videos.map(({ id }) => [id, urls[id]?.trim()]).filter(([, url]) => url),
      );
      // The other addresses stay in the settings, for when their video is restored.
      const others = Object.entries(course.info.videoUrls ?? {}).filter(
        ([id]) => !videos.some((video) => video.id === id),
      );
      await data.updateCourse(courseId, {
        videoUrls: { ...Object.fromEntries(others), ...videoUrls },
      });
      // The version is of the list shown here: the server refuses to publish anything else.
      await onStart({
        kind: "export",
        options: {
          version: info.version,
          videoUrls,
          base: folder(base),
          exclude: {
            transcripts: without.includes("transcripts"),
            speakerNotes: without.includes("speakerNotes"),
            edited: without.includes("edited"),
            editedSections: without.includes("editedSections"),
            exams: without
              .filter((key) => key.startsWith("exam:"))
              .map((key) => key.slice(5)),
          },
        },
      });
      onClose();
    } catch (reason) {
      if (reason instanceof HttpError && reason.status === 409) {
        setError("課程內容剛剛有變動，上面已經更新。請看過再開始匯出。");
        setInfo(null);
        look();
      } else setError(`無法開始：${errorMessage(reason)}`);
    } finally {
      setBusy(false);
    }
  };
  const contents = info?.contents;
  const ownSections = contents?.exams
    .filter((exam) => !without.includes(`exam:${exam.id}`))
    .reduce((sum, exam) => sum + exam.editedSections, 0);
  const choices: [key: string, label: string][] = contents
    ? [
        ...(contents.transcripts
          ? [["transcripts", `逐字稿（${contents.transcripts} 部錄影）`]]
          : []),
        ...(contents.speakerNotes
          ? [
              [
                "speakerNotes",
                `投影片裡的講者備註（${contents.speakerNotes} 頁）`,
              ],
            ]
          : []),
        ...(contents.editedNotes
          ? [["edited", `你自己編輯過的筆記（${contents.editedNotes} 頁）`]]
          : []),
        ...(ownSections
          ? [["editedSections", `你自己編輯過的講義（${ownSections} 節）`]]
          : []),
        ...contents.exams
          .filter((exam) => exam.sections || exam.questions)
          .map((exam) => {
            const sections =
              exam.sections -
              (without.includes("editedSections") ? exam.editedSections : 0);
            const parts = [
              sections && `${sections} 節講義`,
              exam.questions && `${exam.questions} 題和解答`,
            ].filter(Boolean);
            return [
              `exam:${exam.id}`,
              `考前複習「${exam.title}」（${parts.join("、") || "只剩你編輯過的講義，不會放上去"}）`,
            ];
          }),
      ].map(([key, label]) => [key, label])
    : [];
  const withheld = contents?.exams.filter((exam) => exam.withheld) ?? [];
  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="sm:max-w-lg">
        <form onSubmit={submit} className="grid gap-4">
          <div className="grid gap-1.5">
            <DialogTitle>匯出網站</DialogTitle>
            <DialogDescription>
              做成一份只能閱讀的網站（ZIP），解壓縮後放到任何網頁空間就能分享。不含錄影檔。
            </DialogDescription>
          </div>
          {info?.latest && (
            <div className="flex flex-wrap items-center gap-2 text-[0.8125rem]">
              <span className="min-w-0 flex-1">
                上次匯出：
                {new Date(info.latest.createdAt).toLocaleString("zh-TW", {
                  month: "numeric",
                  day: "numeric",
                  hour: "2-digit",
                  minute: "2-digit",
                  hour12: false,
                })}
              </span>
              <DownloadSite courseId={courseId} job={info.latest.job} />
            </div>
          )}
          {infoError ? (
            <div
              role="alert"
              className="flex flex-wrap items-center gap-2 text-[0.8125rem] text-destructive"
            >
              <span className="min-w-0 flex-1">
                讀不到這次會公開的內容：{infoError}
              </span>
              <RetryButton onClick={look} />
            </div>
          ) : (
            <fieldset className="min-w-0 text-[0.8125rem]">
              <legend className="mb-2 text-[0.78125rem] font-medium">
                拿到網址的人都看得到
              </legend>
              {contents ? (
                <div className="grid max-h-[30dvh] gap-1.5 overflow-y-auto">
                  <p>
                    {contents.decks} 份投影片（{contents.slides} 頁）和{" "}
                    {contents.notes} 頁筆記
                    {contents.videos.length > 0 &&
                      `，以及 ${contents.videos.length} 部錄影的名稱、日期和對應的頁面`}
                  </p>
                  {choices.map(([key, label]) => (
                    <label key={key} className="flex items-start gap-2.5">
                      <input
                        type="checkbox"
                        className="mt-0.5 size-3.5 accent-[var(--brand)]"
                        checked={!without.includes(key)}
                        onChange={(event) =>
                          setWithout((old) =>
                            event.target.checked
                              ? old.filter((item) => item !== key)
                              : [...old, key],
                          )
                        }
                      />
                      <span className="min-w-0 [overflow-wrap:anywhere]">
                        {label}
                      </span>
                    </label>
                  ))}
                  {contents.unconverted.length > 0 && (
                    <p className="[overflow-wrap:anywhere]">
                      還沒轉換，這次不會放上去：
                      {contents.unconverted.join("、")}
                    </p>
                  )}
                  {withheld.length > 0 && (
                    <p className="[overflow-wrap:anywhere]">
                      {withheld.map((exam) => `「${exam.title}」`).join("、")}
                      有些講義或題目用到沒公開的投影片，或看不出用了哪些，那些部分不會放上去。
                    </p>
                  )}
                </div>
              ) : (
                <p role="status">正在整理會公開的內容…</p>
              )}
            </fieldset>
          )}
          <Field
            label="網站會放在哪個路徑"
            value={base}
            placeholder="/"
            error={badBase}
            hint="放在網域最上層就留空；GitHub Pages 請填專案名稱，例如 /my-notes/"
            onChange={(event) => setBase(event.target.value)}
          />
          {videos.length > 0 && (
            <fieldset className="grid min-w-0 gap-3">
              <legend className="mb-2 text-[0.78125rem] font-medium">
                錄影的公開網址（選填）
                <span className="block font-normal text-muted-foreground">
                  填了，筆記裡的時間點才能在網站上播放。
                </span>
              </legend>
              <div className="grid max-h-56 gap-3 overflow-y-auto p-0.5">
                {videos.map((video) => (
                  <Field
                    key={video.id}
                    type="url"
                    label={video.title}
                    placeholder="https://"
                    value={urls[video.id] ?? ""}
                    error={badUrl(urls[video.id])}
                    onChange={(event) =>
                      setUrls({ ...urls, [video.id]: event.target.value })
                    }
                  />
                ))}
              </div>
            </fieldset>
          )}
          {error && (
            <p role="alert" className="text-[0.8125rem] text-destructive">
              {error}
            </p>
          )}
          <div className="flex justify-end gap-2">
            <Button type="button" variant="ghost" onClick={onClose}>
              取消
            </Button>
            <Button type="submit" disabled={busy || !info}>
              {busy ? "開始中…" : "開始匯出"}
            </Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}
