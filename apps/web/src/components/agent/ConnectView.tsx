// Adapted from open-slide's agent/connect-view.tsx (MIT, Copyright (c) 2026 Yiwei Ho).
import { Check, Copy, RotateCw } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import type { Account } from "@/lib/types";
import { cn, copyText } from "@/lib/utils";
import { PROVIDER_NAME, ProviderLogo } from "./ProviderLogo";

const LOGIN: Record<Account["provider"], string> = {
  claude: "claude auth login",
  codex: "codex login",
};

export function ConnectView({
  accounts,
  error,
  onRefresh,
}: {
  accounts: Account[];
  error: string | null;
  onRefresh: () => Promise<void>;
}) {
  const [checking, setChecking] = useState(false);
  // Coming back from the terminal: see the new login without having to press anything.
  useEffect(() => {
    const check = () => void onRefresh();
    window.addEventListener("focus", check);
    return () => window.removeEventListener("focus", check);
  }, [onRefresh]);
  const none = !accounts.some((account) => account.loggedIn);
  const providers: Account[] = accounts.length
    ? accounts
    : (["claude", "codex"] as const).map((provider) => ({
        id: provider,
        provider,
        label: PROVIDER_NAME[provider],
        loggedIn: false,
        models: [],
        efforts: [],
      }));
  return (
    <div className="flex flex-col gap-4 px-4 py-5">
      <div>
        <h2 className="text-[0.9375rem] font-semibold">
          {none ? "連上你的 AI 帳號" : "帳號連線"}
        </h2>
        <p className="mt-1.5 text-[0.78125rem] leading-relaxed text-muted-foreground">
          用這台電腦上登入的帳號，費用算在你自己的訂閱方案裡。
        </p>
      </div>
      {error && (
        <p className="rounded-[6px] bg-destructive/8 px-3 py-2 text-[0.78125rem] text-destructive">
          讀取帳號失敗：{error}
        </p>
      )}
      <ul className="flex flex-col gap-2">
        {providers.map((account) => (
          <li
            key={account.id}
            className="rounded-[8px] border border-border bg-card p-3 shadow-edge"
          >
            <div className="flex items-center justify-between gap-2">
              <div className="min-w-0">
                <p className="flex items-center gap-1.5 text-[0.8125rem] font-semibold">
                  <ProviderLogo
                    provider={account.provider}
                    className="size-3.5 shrink-0"
                  />
                  {PROVIDER_NAME[account.provider]}
                </p>
                <p className="mt-0.5 truncate text-[0.75rem] text-muted-foreground">
                  {account.provider === "claude"
                    ? account.plan
                      ? `${account.plan} 方案`
                      : "Claude Code"
                    : account.label}
                </p>
              </div>
              <span
                className={cn(
                  "inline-flex shrink-0 items-center gap-1 rounded-[5px] px-2 py-1 text-[0.75rem] font-medium",
                  account.loggedIn
                    ? "bg-success/12 text-success"
                    : "bg-muted text-muted-foreground",
                )}
              >
                {account.loggedIn && <Check className="size-3" aria-hidden />}
                {account.loggedIn ? "已連線" : "未登入"}
              </span>
            </div>
            {!account.loggedIn && (
              <div className="mt-2.5 flex flex-col gap-1.5">
                <p className="text-[0.75rem] text-muted-foreground">
                  {account.loginCommand
                    ? "登入伺服器，在安裝資料夾貼上這行並照著登入："
                    : "打開終端機，貼上這行並照著登入："}
                </p>
                <div className="flex items-center gap-1.5">
                  <code className="block min-w-0 flex-1 overflow-x-auto rounded-[5px] bg-muted px-2 py-1.5 font-mono text-[0.75rem] whitespace-nowrap select-all">
                    {account.loginCommand ?? LOGIN[account.provider]}
                  </code>
                  <Button
                    variant="outline"
                    size="xs"
                    onClick={() =>
                      void copyText(
                        account.loginCommand ?? LOGIN[account.provider],
                      ).then((ok) =>
                        ok
                          ? toast.success("已複製")
                          : toast.error("無法複製，請直接選取文字"),
                      )
                    }
                  >
                    <Copy /> 複製
                  </Button>
                </div>
              </div>
            )}
          </li>
        ))}
      </ul>
      <Button
        size="sm"
        variant="outline"
        className="self-start"
        disabled={checking}
        onClick={async () => {
          setChecking(true);
          try {
            await onRefresh();
          } finally {
            setChecking(false);
          }
        }}
      >
        <RotateCw className={cn(checking && "animate-spin")} />{" "}
        {checking ? "檢查中…" : "重新檢查"}
      </Button>
    </div>
  );
}
