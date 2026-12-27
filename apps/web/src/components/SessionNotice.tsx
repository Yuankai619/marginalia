import { useEffect, useSyncExternalStore } from "react";
import { loginEnabled, onSessionChange, sessionExpired } from "@/lib/session";

/** Stays until the owner has signed in again in another tab; this page keeps its drafts and recordings meanwhile. */
export function SessionNotice() {
  const expired = useSyncExternalStore(onSessionChange, sessionExpired);
  useEffect(() => {
    if (!expired) return;
    const check = () => void loginEnabled().catch(() => {});
    window.addEventListener("focus", check);
    return () => window.removeEventListener("focus", check);
  }, [expired]);
  if (!expired) return null;
  return (
    <div
      role="alert"
      className="fixed inset-x-0 top-0 z-[100] flex flex-wrap items-center justify-center gap-x-4 gap-y-1 bg-destructive px-4 py-2.5 text-[14px] text-white"
    >
      登入已過期，這一頁的內容還在。
      <a
        href="/login"
        target="_blank"
        rel="noreferrer"
        className="font-medium underline underline-offset-4"
      >
        在新分頁登入
      </a>
    </div>
  );
}
