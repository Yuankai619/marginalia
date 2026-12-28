import { CircleAlert, Fingerprint } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { AppShell } from "@/components/AppShell";
import { Button, ButtonLink } from "@/components/ui/button";
import { EmptyState, LoadingState, RetryButton } from "@/components/ui/states";
import { useTitle } from "@/lib/use-title";
import { errorMessage } from "@/lib/utils";
import { request, type Voiceprint } from "./api";
import { useAsk } from "./ask";
import { field } from "./Recorder";

function Entry({
  item,
  items,
  reload,
}: {
  item: Voiceprint;
  items: Voiceprint[];
  reload: () => void;
}) {
  const [name, setName] = useState(item.name);
  const [target, setTarget] = useState("");
  const [busy, setBusy] = useState(false);
  const { ask, dialog } = useAsk();
  async function change(action: "rename" | "merge" | "delete") {
    const path = `/voiceprints/${item.id}`;
    const destination = items.find((v) => v.id === target);
    if (
      action === "delete" &&
      !(await ask({
        title: `刪除「${item.name}」的聲紋？`,
        description: "全部樣本都會刪除，無法復原。已錄製的媒體與姓名會保留。",
        confirm: "刪除聲紋",
        danger: true,
      }))
    )
      return;
    if (
      action === "merge" &&
      (!destination ||
        !(await ask({
          title: `將「${item.name}」合併到「${destination.name}」？`,
          description: "兩份樣本會變成同一個人的，合併後無法復原。",
          confirm: "合併聲紋",
        })))
    )
      return;
    setBusy(true);
    try {
      if (action === "delete") await request(path, "DELETE");
      else if (action === "rename")
        await request(path, "PATCH", { name: name.trim() });
      else
        await request(`/voiceprints/${target}/merge`, "POST", {
          source: item.id,
        });
      toast.success(
        action === "delete"
          ? `已刪除「${item.name}」的聲紋`
          : action === "rename"
            ? `已改名為「${name.trim()}」`
            : `已合併到「${destination?.name}」`,
      );
      reload();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <li className="grid gap-3 py-5">
      <div className="flex flex-wrap items-center gap-2">
        <input
          className={`${field} max-w-64`}
          aria-label={`${item.name} 的姓名`}
          value={name}
          maxLength={120}
          onChange={(e) => setName(e.target.value)}
        />
        <Button
          variant="outline"
          disabled={busy || !name.trim() || name.trim() === item.name}
          onClick={() => change("rename")}
        >
          儲存姓名
        </Button>
        <span className="text-[0.8125rem]">
          {item.samples} 個樣本，建立於{" "}
          {new Date(item.createdAt).toLocaleDateString("zh-TW")}
        </span>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        {items.length > 1 && (
          <>
            <select
              aria-label={`將${item.name}的聲紋合併至`}
              className={`${field} max-w-64`}
              value={target}
              onChange={(e) => setTarget(e.target.value)}
            >
              <option value="">選擇要合併到的姓名</option>
              {items
                .filter((v) => v.id !== item.id)
                .map((v, i) => (
                  <option key={v.id} value={v.id}>
                    {v.name}（{i + 1}）
                  </option>
                ))}
            </select>
            <Button
              disabled={busy || !target}
              variant="outline"
              onClick={() => change("merge")}
            >
              合併聲紋
            </Button>
          </>
        )}
        <Button
          variant="ghost"
          className="ml-auto text-destructive"
          disabled={busy}
          onClick={() => change("delete")}
        >
          刪除聲紋
        </Button>
        {dialog}
      </div>
    </li>
  );
}

export default function Library() {
  useTitle("聲紋庫");
  const [items, setItems] = useState<Voiceprint[] | null>(null);
  const [error, setError] = useState("");
  const load = useCallback(() => {
    setError("");
    request<Voiceprint[]>("/voiceprints").then(setItems, (e) =>
      setError(errorMessage(e)),
    );
  }, []);
  useEffect(load, [load]);
  return (
    <AppShell
      crumbs={[{ label: "錄製", to: "/record" }, { label: "聲紋庫" }]}
      actions={
        <ButtonLink variant="outline" to="/record">
          回到錄製
        </ButtonLink>
      }
    >
      <div className="mx-auto w-full max-w-3xl px-4 py-10 sm:px-6">
        <h1 className="text-2xl font-semibold">本機聲紋庫</h1>
        <p className="mt-2 mb-5 text-sm leading-6">
          聲紋用來辨識後續錄製。改名、合併或刪除不會改寫過去的逐字稿。
        </p>
        {error ? (
          <EmptyState
            tone="error"
            icon={CircleAlert}
            title="讀不到聲紋庫"
            description={error}
            action={<RetryButton onClick={load} />}
          />
        ) : !items ? (
          <LoadingState />
        ) : items.length ? (
          <ul className="divide-y divide-border border-y border-border">
            {items.map((item) => (
              <Entry
                key={item.id + item.name}
                item={item}
                items={items}
                reload={load}
              />
            ))}
          </ul>
        ) : (
          <EmptyState
            icon={Fingerprint}
            title="還沒有聲紋"
            description="在錄製結果編輯說話者姓名時，可一併儲存聲紋。"
          />
        )}
      </div>
    </AppShell>
  );
}
