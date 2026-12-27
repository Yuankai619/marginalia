import { useEffect, useState } from "react";
import { data } from "@/lib/data";
import type { Account } from "@/lib/types";

/** Says what is unavailable while nobody is signed in to Claude; the local steps keep working. */
export function ClaudeNotice() {
  const [accounts, setAccounts] = useState<Account[]>([]);
  useEffect(() => {
    if (data.editable) data.accounts().then(setAccounts, () => {});
  }, []);
  const claude = accounts.find((account) => account.provider === "claude");
  if (!claude || claude.loggedIn) return null;
  const other = accounts.some((account) => account.loggedIn);
  return (
    <p className="rounded-[10px] border border-border bg-card px-4 py-3 text-[13px] leading-relaxed">
      尚未登入 Claude，
      {other ? "不能產生筆記。" : "不能產生筆記、使用 AI 助教，或出題與批改。"}
      現在按「產生筆記」只會轉出投影片和逐字稿。
    </p>
  );
}
