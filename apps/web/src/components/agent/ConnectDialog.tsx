import { CircleAlert } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { data } from "@/lib/data";
import type { Account } from "@/lib/types";
import { errorMessage } from "@/lib/utils";
import { ConnectView } from "./ConnectView";

/** The account connection steps, for pages without the assistant panel. */
export function ConnectDialog({
  open,
  onOpenChange,
  accounts,
  error,
  onRefresh,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  accounts: Account[];
  error: string | null;
  onRefresh: () => Promise<void>;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="p-2">
        <DialogTitle className="sr-only">AI 帳號</DialogTitle>
        <ConnectView accounts={accounts} error={error} onRefresh={onRefresh} />
      </DialogContent>
    </Dialog>
  );
}

const claudeReady = (accounts: Account[]) =>
  accounts.some((item) => item.provider === "claude" && item.loggedIn);

/** Whether Claude can be used: null until the accounts have answered. */
export type ClaudeState = "ready" | "missing" | "unknown" | null;

/** Shown before work that needs Claude when nobody is logged in, instead of letting the job fail later. */
export function ConnectNotice({
  onState,
}: {
  onState: (state: ClaudeState) => void;
}) {
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [state, setState] = useState<ClaudeState>(null);
  const [error, setError] = useState<string | null>(null);
  const [checking, setChecking] = useState(false);
  const [open, setOpen] = useState(false);
  const load = useCallback(async () => {
    setChecking(true);
    try {
      const next = await data.accounts();
      setAccounts(next);
      setError(null);
      setState(claudeReady(next) ? "ready" : "missing");
    } catch (reason) {
      setError(errorMessage(reason));
      // Not being able to ask says nothing about the login; an earlier answer still stands.
      setState((old) => old ?? "unknown");
    } finally {
      setChecking(false);
    }
  }, []);
  useEffect(() => void load(), [load]);
  useEffect(() => onState(state), [onState, state]);
  if (state === null || state === "ready") return null;
  const unknown = state === "unknown";
  return (
    <div
      role={unknown ? "alert" : undefined}
      className="flex flex-wrap items-center gap-x-3 gap-y-2 rounded-[8px] bg-warning/10 px-3 py-2.5 text-[0.8125rem]"
    >
      <CircleAlert className="size-4 shrink-0 text-warning" aria-hidden />
      <span className="min-w-0 flex-1 basis-40">
        {unknown
          ? `還無法確認 Claude 帳號：${error}`
          : "寫筆記要用你的 Claude 帳號，這台電腦還沒登入。"}
      </span>
      {unknown ? (
        <Button
          variant="outline"
          size="sm"
          disabled={checking}
          onClick={() => void load()}
        >
          {checking ? "檢查中…" : "重新檢查"}
        </Button>
      ) : (
        <Button variant="outline" size="sm" onClick={() => setOpen(true)}>
          連上 Claude
        </Button>
      )}
      <ConnectDialog
        open={open}
        onOpenChange={setOpen}
        accounts={accounts.filter((item) => item.provider === "claude")}
        error={error}
        onRefresh={load}
      />
    </div>
  );
}
