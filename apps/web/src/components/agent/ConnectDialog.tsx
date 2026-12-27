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

/** Shown before work that needs Claude when nobody is logged in, instead of letting the job fail later. */
export function ConnectNotice({
  onReady,
}: {
  /** Told whether Claude can be used; stays silent while that is unknown. */
  onReady?: (ready: boolean) => void;
}) {
  const [accounts, setAccounts] = useState<Account[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  const load = useCallback(async () => {
    try {
      const next = await data.accounts();
      setAccounts(next);
      setError(null);
      onReady?.(claudeReady(next));
    } catch (reason) {
      setError(errorMessage(reason));
    }
  }, [onReady]);
  useEffect(() => void load(), [load]);
  if (!accounts || claudeReady(accounts)) return null;
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-2 rounded-[8px] bg-warning/10 px-3 py-2.5 text-[0.8125rem]">
      <CircleAlert className="size-4 shrink-0 text-warning" aria-hidden />
      <span className="min-w-0 flex-1 basis-40">
        寫筆記要用你的 Claude 帳號，這台電腦還沒登入。
      </span>
      <Button variant="outline" size="sm" onClick={() => setOpen(true)}>
        連上 Claude
      </Button>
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
