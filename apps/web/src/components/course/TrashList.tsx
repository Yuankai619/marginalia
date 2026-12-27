import { Trash2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { data } from "@/lib/data";
import type { DamagedTrash, TrashEntry } from "@/lib/types";
import { errorMessage } from "@/lib/utils";

const KIND: Record<TrashEntry["kind"], string> = {
  course: "課程",
  deck: "投影片",
  video: "錄影",
  exam: "考前複習",
  upload: "考古題檔案",
};
const when = (value: string) =>
  new Date(value).toLocaleString("zh-TW", {
    month: "numeric",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });

/** 「最近刪除」: what the undo toast offered, for as long as the server keeps it. Hidden while there is nothing. */
export function TrashList({
  courseId,
  version,
  onRestored,
}: {
  /** Only this course's things; without it, deleted courses. */
  courseId?: string;
  /** Changes when something was deleted or restored elsewhere on the page. */
  version: unknown;
  onRestored: () => void;
}) {
  const [entries, setEntries] = useState<TrashEntry[]>([]);
  const [damaged, setDamaged] = useState<DamagedTrash[]>([]);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const load = useCallback(async () => {
    const all: (TrashEntry | DamagedTrash)[] = await data
      .trash()
      .catch(() => []);
    setEntries(
      all
        .filter((entry): entry is TrashEntry => !entry.damaged)
        .filter((entry) =>
          courseId ? entry.course === courseId : entry.kind === "course",
        ),
    );
    // There is no telling which course these came from.
    setDamaged(
      courseId
        ? []
        : all.filter((entry): entry is DamagedTrash => !!entry.damaged),
    );
  }, [courseId]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: version asks for a fresh list
  useEffect(() => void load(), [load, version]);
  if (!data.editable || (!entries.length && !damaged.length && !open))
    return null;
  return (
    <div>
      <Button variant="ghost" size="sm" onClick={() => setOpen(true)}>
        <Trash2 /> 最近刪除（{entries.length + damaged.length}）
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent>
          <div className="grid gap-1.5">
            <DialogTitle>最近刪除</DialogTitle>
            <DialogDescription>刪除 30 天後就無法復原。</DialogDescription>
          </div>
          {entries.length ? (
            <ul className="max-h-[50dvh] divide-y divide-hairline overflow-y-auto rounded-[8px] border border-border">
              {entries.map((entry) => (
                <li
                  key={entry.token}
                  className="flex items-center gap-3 px-3 py-2"
                >
                  <div className="min-w-0 flex-1">
                    <p className="text-[0.8125rem] font-medium [overflow-wrap:anywhere]">
                      {entry.title}
                    </p>
                    <p className="nums text-[0.75rem] text-muted-foreground">
                      {KIND[entry.kind]}，{when(entry.deletedAt)} 刪除
                    </p>
                  </div>
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={busy}
                    aria-label={`復原「${entry.title}」`}
                    onClick={async () => {
                      setBusy(true);
                      try {
                        await data.restore(entry.token);
                        toast.success(`已復原「${entry.title}」`);
                        onRestored();
                        await load();
                      } catch (error) {
                        toast.error("復原失敗", {
                          description: errorMessage(error),
                        });
                      } finally {
                        setBusy(false);
                      }
                    }}
                  >
                    復原
                  </Button>
                </li>
              ))}
            </ul>
          ) : (
            !damaged.length && (
              <p className="py-4 text-center text-[0.8125rem] text-muted-foreground">
                沒有可以復原的項目
              </p>
            )
          )}
          {damaged.length > 0 && (
            <div className="text-[0.8125rem]">
              <p>
                有 {damaged.length}{" "}
                個項目的紀錄讀不出來，沒辦法從這裡復原。檔案還在課程資料夾旁的
                .trash 裡：
              </p>
              <ul className="mt-1 [overflow-wrap:anywhere]">
                {damaged.map((entry) => (
                  <li key={entry.token} className="font-mono text-[0.75rem]">
                    {entry.token}
                  </li>
                ))}
              </ul>
            </div>
          )}
        </DialogContent>
      </Dialog>
    </div>
  );
}
