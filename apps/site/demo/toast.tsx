// Stands in for sonner, which injects a <style> element the site's CSP refuses.
import { X } from "lucide-react";
import { type ReactNode, useSyncExternalStore } from "react";
import { Button } from "@/components/ui/button";

type Options = {
  description?: ReactNode;
  duration?: number;
  action?: { label: string; onClick: () => void };
};
type Item = Options & { id: number; text: ReactNode };
let items: Item[] = [];
let count = 0;
const listeners = new Set<() => void>();
const set = (next: Item[]) => {
  items = next;
  for (const notify of listeners) notify();
};
const dismiss = (id?: number | string) =>
  set(id === undefined ? [] : items.filter((item) => item.id !== id));
const show = (text: ReactNode, options: Options = {}) => {
  const id = ++count;
  set([...items.slice(-1), { ...options, id, text }]);
  if (options.duration !== Number.POSITIVE_INFINITY)
    setTimeout(() => dismiss(id), options.duration ?? 5000);
  return id;
};
export const toast = Object.assign(show, {
  success: show,
  error: show,
  info: show,
  dismiss,
});

/** Where an export ends here: what the website would show, instead of a file. */
export const showExport = (open: string[], left: string[]) =>
  show("網站上會公開這些內容", {
    duration: Number.POSITIVE_INFINITY,
    description: (
      <>
        <ul className="list-disc pl-5">
          {open.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
        {left.length > 0 && <p className="mt-1">不會公開：{left.join("、")}</p>}
        <p className="mt-1">示範到這裡為止，沒有產生 ZIP。</p>
      </>
    ),
  });

export function Toaster() {
  const shown = useSyncExternalStore(
    (notify) => {
      listeners.add(notify);
      return () => listeners.delete(notify);
    },
    () => items,
  );
  return (
    <section
      aria-label="通知"
      aria-live="polite"
      className="pointer-events-none fixed inset-x-0 top-14 z-[100] grid justify-items-center gap-2 px-3"
    >
      {shown.map((item) => (
        <div
          key={item.id}
          className="rise-in pointer-events-auto flex w-full max-w-sm items-start gap-2 rounded-[8px] border border-border bg-popover px-3 py-2.5 text-[0.8125rem] shadow-overlay"
        >
          <div className="min-w-0 flex-1">
            <p className="font-medium">{item.text}</p>
            {item.description && (
              <div className="mt-0.5">{item.description}</div>
            )}
          </div>
          {item.action && (
            <Button size="xs" onClick={item.action.onClick}>
              {item.action.label}
            </Button>
          )}
          <Button
            size="icon-xs"
            variant="ghost"
            aria-label="關閉通知"
            onClick={() => dismiss(item.id)}
          >
            <X />
          </Button>
        </div>
      ))}
    </section>
  );
}
