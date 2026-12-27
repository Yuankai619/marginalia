import { FileAudio, FileVideo, Fingerprint } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import { toast } from "sonner";
import { AppShell } from "@/components/AppShell";
import { Button } from "@/components/ui/button";
import { LoadingState } from "@/components/ui/states";
import { data } from "@/lib/data";
import type { Course } from "@/lib/types";
import { errorMessage } from "@/lib/utils";
import { type Recording, request } from "./api";
import { Recorder } from "./Recorder";
import { exclusive, spool } from "./spool";

function Pending({ item, refresh }: { item: Recording; refresh: () => void }) {
  const [busy, setBusy] = useState(false);
  const navigate = useNavigate();
  async function handle(discard: boolean) {
    if (discard && !window.confirm("確定捨棄這次錄製的所有分段？")) return;
    setBusy(true);
    try {
      await exclusive(item.id, async () => {
        const queue = await spool(item.id);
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
    </div>
  );
}

export default function Recordings() {
  const [params] = useSearchParams();
  const [courses, setCourses] = useState<Course[]>([]);
  const [items, setItems] = useState<Recording[] | null>(null);
  const [error, setError] = useState("");
  const navigate = useNavigate();
  const refresh = useCallback(() => {
    Promise.all([data.courses(), request<Recording[]>("/recordings")]).then(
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
    if (!items?.some((item) => item.state === "processing")) return;
    const timer = setTimeout(refresh, 4000);
    return () => clearTimeout(timer);
  }, [refresh, items]);
  const titles = new Map(courses.map((c) => [c.id, c.title]));
  return (
    <AppShell
      crumbs={[{ label: "錄製" }]}
      actions={
        <Button variant="outline" render={<Link to="/voiceprints" />}>
          <Fingerprint />
          聲紋庫
        </Button>
      }
    >
      <main className="mx-auto grid w-full max-w-5xl gap-10 px-4 py-8 sm:px-6 sm:py-12 md:grid-cols-2">
        <Recorder
          courses={courses}
          initial={params.get("course") ?? ""}
          onRefresh={refresh}
          onFinish={(id) => navigate(`/record/${id}`)}
        />
        <section className="min-w-0">
          <h2 className="mb-5 text-xl font-semibold">錄製紀錄</h2>
          {error ? (
            <div role="alert" className="grid gap-2 text-sm">
              {error}
              <Button onClick={refresh}>重試</Button>
            </div>
          ) : !items ? (
            <LoadingState />
          ) : items.length === 0 ? (
            <p className="border-t border-border py-5 text-sm">
              還沒有錄製紀錄。
            </p>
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
                    <div className="mt-1 truncate text-[13px] text-muted-foreground">
                      {new Date(item.createdAt).toLocaleString("zh-TW", {
                        month: "numeric",
                        day: "numeric",
                        hour: "2-digit",
                        minute: "2-digit",
                      })}
                      　{titles.get(item.course)}
                    </div>
                  </div>
                  {item.state === "recording" ? (
                    <Pending item={item} refresh={refresh} />
                  ) : (
                    <Button
                      variant="outline"
                      size="sm"
                      render={<Link to={`/record/${item.id}`} />}
                    >
                      {
                        {
                          ready: "查看結果",
                          processing: "查看進度",
                          failed: "處理失敗，重試",
                        }[item.state]
                      }
                    </Button>
                  )}
                </li>
              ))}
            </ul>
          )}
        </section>
      </main>
    </AppShell>
  );
}
