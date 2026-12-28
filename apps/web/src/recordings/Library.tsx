import { CircleAlert, Fingerprint } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { AppShell } from "@/components/AppShell";
import { Button, ButtonLink } from "@/components/ui/button";
import { EmptyState, LoadingState, RetryButton } from "@/components/ui/states";
import { useTitle } from "@/lib/use-title";
import { errorMessage } from "@/lib/utils";
import { request, type Voiceprint, type VoiceprintSample } from "./api";
import { useAsk } from "./ask";
import { field } from "./Recorder";

const localTime = (value: string) => new Date(value).toLocaleString("zh-TW");

function SampleInfo({
  sample,
  number,
}: {
  sample: VoiceprintSample;
  number: number;
}) {
  const { source, addedAt } = sample;
  return (
    <span className="grid min-w-0 flex-1 gap-0.5 break-words text-[0.8125rem]">
      <span className="text-sm font-medium">
        {source
          ? `${source.title}（說話者 ${source.speaker.slice(1)}）`
          : `舊版樣本 ${number}，未記錄來源`}
      </span>
      {source && <span>錄製時間 {localTime(source.recordedAt)}</span>}
      <span>
        {addedAt ? `加入時間 ${localTime(addedAt)}` : "未記錄加入時間"}
      </span>
    </span>
  );
}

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
  const [samples, setSamples] = useState<VoiceprintSample[] | null>(null);
  const [expanded, setExpanded] = useState(false);
  useEffect(() => {
    if (!expanded) return;
    let active = true;
    request<VoiceprintSample[]>(`/voiceprints/${item.id}/samples`).then(
      (rows) => active && setSamples(rows),
      (e) => {
        if (!active) return;
        toast.error(errorMessage(e));
        setExpanded(false);
        reload();
      },
    );
    return () => {
      active = false;
    };
  }, [expanded, item, reload]);

  async function remove(sample: VoiceprintSample, number: number) {
    if (
      !(await ask({
        title: `移除「${item.name}」的這個樣本？`,
        description: (
          <>
            <SampleInfo sample={sample} number={number} />
            {samples?.length === 1 && "這是最後一個樣本，這筆聲紋也會刪除。"}
            移除後無法復原。過去的逐字稿會保留。
          </>
        ),
        confirm: "移除樣本",
        danger: true,
      }))
    )
      return;
    setBusy(true);
    try {
      await request(`/voiceprints/${item.id}/samples/${sample.id}`, "DELETE");
      toast.success("已移除樣本。請檢查其他錄製中自動辨識的姓名。");
      setSamples((rows) => rows?.filter((s) => s.id !== sample.id) ?? null);
    } catch (e) {
      setSamples(null);
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
      reload();
    }
  }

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
        <Button
          variant="outline"
          disabled={busy}
          aria-expanded={expanded}
          onClick={() => {
            setSamples(null);
            setExpanded(!expanded);
          }}
        >
          {expanded ? "收合樣本" : `查看 ${item.samples} 個樣本`}
        </Button>
        <span className="text-[0.8125rem]">
          建立於 {new Date(item.createdAt).toLocaleDateString("zh-TW")}
        </span>
      </div>
      {expanded && !samples && <LoadingState />}
      {expanded && samples && (
        <ol className="divide-y divide-hairline text-sm">
          {samples.map((sample, index) => (
            <li key={sample.id} className="flex items-center gap-3 py-2">
              <SampleInfo sample={sample} number={index + 1} />
              <Button
                variant="ghost"
                size="sm"
                className="text-destructive"
                disabled={busy}
                onClick={() => remove(sample, index + 1)}
              >
                移除樣本
              </Button>
            </li>
          ))}
        </ol>
      )}
      <div className="flex flex-wrap items-center gap-2">
        {items.length > 1 && (
          <>
            <select
              aria-label={`將${item.name}的聲紋合併至`}
              className={`${field} max-w-64`}
              value={target}
              onChange={(e) => setTarget(e.target.value)}
            >
              <option value="">選擇同一個人的另一筆</option>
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
    <AppShell crumbs={[{ label: "錄製", to: "/record" }, { label: "聲紋庫" }]}>
      <div className="mx-auto w-full max-w-3xl px-4 py-10 sm:px-6">
        <h1 className="text-2xl font-semibold">聲紋庫</h1>
        <p className="mt-2 mb-5 text-sm leading-6">
          之後的錄製會用聲紋認出說話者。改名、合併或刪除都不會動到已有的逐字稿。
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
            description="在錄製結果幫說話者填上姓名時，可以一起儲存聲紋。"
            action={<ButtonLink to="/record">前往錄製</ButtonLink>}
          />
        )}
      </div>
    </AppShell>
  );
}
