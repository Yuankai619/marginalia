import { CircleAlert, FileAudio, FileVideo, Fingerprint } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import { toast } from "sonner";
import { AppShell } from "@/components/AppShell";
import { Button, ButtonLink } from "@/components/ui/button";
import { EmptyState, LoadingState, RetryButton } from "@/components/ui/states";
import { data } from "@/lib/data";
import type { Course } from "@/lib/types";
import { useTitle } from "@/lib/use-title";
import { errorMessage } from "@/lib/utils";
import { type Recording, request, sessionPath } from "./api";
import { useAsk } from "./ask";
import { Recorder } from "./Recorder";
import { exclusive, pendingParts, spool, writerFor } from "./spool";

function Pending({ item, refresh }: { item: Recording; refresh: () => void }) {
  const [busy, setBusy] = useState(false);
  const navigate = useNavigate();
  const { ask, dialog } = useAsk();
  async function handle(discard: boolean) {
    const force = !writerFor(item.id);
    if (
      force &&
      !(await ask({
        title: "其他裝置的錄製已經停止了嗎？",
        description: "那台裝置可能還在離線錄製。繼續後只會保留已經上傳的內容。",
        confirm: "已停止，繼續",
      }))
    )
      return;
    if (
      discard &&
      !(await ask({
        title: `捨棄「${item.title}」？`,
        description: "這次錄下的內容會全部刪除，無法復原。",
        confirm: "捨棄",
        danger: true,
      }))
    )
      return;
    setBusy(true);
    try {
      await exclusive(item.id, async () => {
        const queue = await spool(item.id, force);
        try {
          if (discard) await queue.discard();
          else {
            await queue.finish();
            navigate(`/record/${item.id}`);
          }
        } finally {
          queue.close();
        }
      });
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      refresh();
      setBusy(false);
    }
  }
  return (
    <div className="flex gap-1">
      <Button
        size="sm"
        variant="outline"
        disabled={busy}
        onClick={() => handle(false)}
      >
        復原並儲存
      </Button>
      <Button
        size="sm"
        variant="ghost"
        disabled={busy}
        onClick={() => handle(true)}
      >
        捨棄
      </Button>
      {dialog}
    </div>
  );
}

function DeleteRecording({
  item,
  refresh,
}: {
  item: Recording;
  refresh: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const { ask, dialog } = useAsk();
  async function remove() {
    if (
      !(await ask({
        title: `刪除「${item.title}」？`,
        description:
          "錄製檔、逐字稿、投影片對應和說話者結果都會刪除，無法復原。聲紋樣本和錄製名稱、時間會留在聲紋庫，可個別移除。",
        confirm: "刪除",
        danger: true,
      }))
    )
      return;
    setBusy(true);
    try {
      await request(sessionPath(item.id), "DELETE");
      toast.success(`已刪除「${item.title}」`);
      refresh();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <>
      <Button
        variant="ghost"
        size="sm"
        disabled={busy}
        aria-label={`刪除「${item.title}」`}
        onClick={remove}
      >
        刪除
      </Button>
      {dialog}
    </>
  );
}

function LocalParts({
  id,
  name,
  refresh,
}: {
  id: string;
  name: string;
  refresh: () => void;
}) {
  const { ask, dialog } = useAsk();
  async function handle(clear: boolean) {
    if (
      clear &&
      !(await ask({
        title: `清除${name}還沒上傳的內容？`,
        description: "清除後無法復原。",
        confirm: "清除",
        danger: true,
      }))
    )
      return;
    try {
      await exclusive(id, async () => {
        const queue = await spool(id);
        try {
          if (clear) await queue.clear();
          else await queue.download();
        } finally {
          queue.close();
        }
      });
      refresh();
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }
  return (
    <div className="mb-3 grid gap-2 border-y border-border py-3 text-sm">
      <p>
        {name}
        還有內容沒上傳，只存在這台裝置。匯出的檔案不一定能直接播放。
      </p>
      <div className="flex gap-2">
        <Button variant="outline" size="sm" onClick={() => handle(false)}>
          匯出本機分段
        </Button>
        <Button variant="ghost" size="sm" onClick={() => handle(true)}>
          清除本機分段
        </Button>
        {dialog}
      </div>
    </div>
  );
}

export default function Recordings() {
  useTitle("錄製");
  const [params] = useSearchParams();
  const [courses, setCourses] = useState<Course[]>([]);
  const [items, setItems] = useState<Recording[] | null>(null);
  const [error, setError] = useState("");
  const [damaged, setDamaged] = useState(0);
  const [local, setLocal] =
    useState<Awaited<ReturnType<typeof pendingParts>>>();
  const navigate = useNavigate();
  const refresh = useCallback(() => {
    pendingParts().then(setLocal, (e) => toast.error(errorMessage(e)));
    Promise.all([
      data.courses(),
      request<Recording[]>("/recordings", "GET", undefined, {
        onHeaders: (h) => setDamaged(Number(h.get("X-Damaged-Recordings"))),
      }),
    ]).then(
      ([courses, items]) => {
        setCourses(courses);
        setItems(items);
        setError("");
      },
      (e) => setError(errorMessage(e)),
    );
  }, []);
  useEffect(refresh, [refresh]);
  useEffect(() => {
    if (!items?.some((item) => item.state === "processing" || item.active))
      return;
    const timer = setTimeout(refresh, 4000);
    return () => clearTimeout(timer);
  }, [refresh, items]);
  const busy = (id: string) => local?.held.has(`marginalia-recording-${id}`);
  // The start of the id is also in the name of the exported file.
  const nameOf = (id: string) => {
    const title = items?.find((item) => item.id === id)?.title;
    if (!title) return `錄製 ${id.slice(0, 8)} `;
    return items?.some((item) => item.id !== id && item.title === title)
      ? `「${title}」（${id.slice(0, 8)}）`
      : `「${title}」`;
  };
  const titles = new Map(courses.map((c) => [c.id, c.title]));
  return (
    <AppShell
      crumbs={[{ label: "錄製" }]}
      actions={
        <ButtonLink variant="outline" size="sm" to="/voiceprints">
          <Fingerprint />
          聲紋庫
        </ButtonLink>
      }
    >
      <div className="mx-auto grid w-full max-w-5xl gap-10 px-4 py-8 sm:px-6 sm:py-12 md:grid-cols-2">
        <Recorder
          courses={courses}
          initial={params.get("course") ?? ""}
          onRefresh={refresh}
          onFinish={(id) => navigate(`/record/${id}`)}
        />
        <section className="min-w-0">
          <h2 className="mb-5 text-xl font-semibold">錄製紀錄</h2>
          {damaged > 0 && (
            <p role="alert" className="mb-3 text-sm text-destructive">
              有 {damaged} 筆錄製紀錄損壞，已略過。
            </p>
          )}
          {local?.ids
            .filter((id) => !busy(id))
            .map((id) => (
              <LocalParts
                key={id}
                id={id}
                name={nameOf(id)}
                refresh={refresh}
              />
            ))}
          {error ? (
            <EmptyState
              tone="error"
              icon={CircleAlert}
              title="讀不到錄製紀錄"
              description={error}
              action={<RetryButton onClick={refresh} />}
            />
          ) : !items ? (
            <LoadingState />
          ) : items.length === 0 ? (
            <EmptyState
              icon={FileAudio}
              title="還沒有錄製紀錄"
              description="錄完會自動轉成逐字稿，並分出說話者。"
              className="rounded-[10px] border border-dashed border-border py-12"
            />
          ) : (
            <ul className="divide-y divide-border border-y border-border">
              {items.map((item) => (
                <li
                  key={item.id}
                  className="flex flex-wrap items-center gap-3 py-4"
                >
                  {item.kind === "audio" ? (
                    <FileAudio className="size-5" aria-hidden />
                  ) : (
                    <FileVideo className="size-5" aria-hidden />
                  )}
                  <div className="min-w-32 flex-1 truncate text-sm">
                    <div className="truncate font-medium">{item.title}</div>
                    <div className="mt-1 flex gap-3 text-[0.8125rem] text-muted-foreground">
                      <span className="shrink-0">
                        {new Date(item.createdAt).toLocaleString("zh-TW", {
                          month: "numeric",
                          day: "numeric",
                          hour: "2-digit",
                          minute: "2-digit",
                        })}
                      </span>
                      <span className="truncate">
                        {titles.get(item.course)}
                      </span>
                    </div>
                  </div>
                  {item.state === "recording" ? (
                    busy(item.id) || (item.active && !writerFor(item.id)) ? (
                      <span className="text-sm">錄製中</span>
                    ) : (
                      <Pending item={item} refresh={refresh} />
                    )
                  ) : (
                    <div className="flex gap-1">
                      <ButtonLink
                        variant="outline"
                        size="sm"
                        to={`/record/${item.id}`}
                      >
                        {
                          {
                            ready: "查看結果",
                            processing: "查看進度",
                            failed: "處理失敗，查看原因",
                          }[item.state]
                        }
                      </ButtonLink>
                      {item.state !== "processing" && (
                        <DeleteRecording item={item} refresh={refresh} />
                      )}
                    </div>
                  )}
                </li>
              ))}
            </ul>
          )}
        </section>
      </div>
    </AppShell>
  );
}
