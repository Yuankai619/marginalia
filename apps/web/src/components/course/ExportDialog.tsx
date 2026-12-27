import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { Field } from "@/components/ui/input";
import { data } from "@/lib/data";
import type { CourseDetail, JobRequest } from "@/lib/types";
import { errorMessage } from "@/lib/utils";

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
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: start from the saved addresses once per opening
  useEffect(() => {
    if (!open) return;
    setUrls(course.info.videoUrls ?? {});
    setError(null);
  }, [open]);
  const badUrl = (value?: string) =>
    value?.trim() && !/^https:\/\/[^\s/]+\.[^\s]+$/i.test(value.trim())
      ? "請貼上 https:// 開頭的網址"
      : null;
  const badBase = BASE.test(folder(base))
    ? null
    : "只能用英文字母、數字和 - _ . 組成的路徑";
  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    if (busy || badBase || Object.values(urls).some(badUrl)) return;
    setBusy(true);
    setError(null);
    try {
      const videoUrls = Object.fromEntries(
        Object.entries(urls)
          .map(([id, url]) => [id, url.trim()])
          .filter(([, url]) => url),
      );
      await data.updateCourse(course.info.id, { videoUrls });
      await onStart({ kind: "export", options: { base: folder(base) } });
      onClose();
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="sm:max-w-lg">
        <form onSubmit={submit} className="grid gap-4">
          <div className="grid gap-1.5">
            <DialogTitle>匯出網站</DialogTitle>
            <DialogDescription>
              做成一份只能閱讀的網站（ZIP），解壓縮後放到任何網頁空間就能分享。裡面有投影片、筆記和考前複習，不含錄影檔。
            </DialogDescription>
          </div>
          <Field
            label="網站會放在哪個路徑"
            value={base}
            placeholder="/"
            error={badBase}
            hint="放在網域最上層就留空；GitHub Pages 請填專案名稱，例如 /my-notes/"
            onChange={(event) => setBase(event.target.value)}
          />
          {course.videos.length > 0 && (
            <fieldset className="grid min-w-0 gap-3">
              <legend className="mb-2 text-[0.78125rem] font-medium">
                錄影的公開網址（選填）
                <span className="block font-normal text-muted-foreground">
                  填了，筆記裡的時間點才能在網站上播放。
                </span>
              </legend>
              <div className="grid max-h-56 gap-3 overflow-y-auto p-0.5">
                {course.videos.map((video) => (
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
              無法開始：{error}
            </p>
          )}
          <div className="flex justify-end gap-2">
            <Button type="button" variant="ghost" onClick={onClose}>
              取消
            </Button>
            <Button type="submit" disabled={busy}>
              {busy ? "開始中…" : "開始匯出"}
            </Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}
