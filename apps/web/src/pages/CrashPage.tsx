import { CircleAlert } from "lucide-react";
import { useRouteError } from "react-router-dom";
import { Button } from "@/components/ui/button";
import { EmptyState, RetryButton } from "@/components/ui/states";
import { siteUrl } from "@/lib/assets";

/** Shown instead of a blank page when a screen fails to render, or when part of the app could not be downloaded. */
export function CrashPage() {
  console.error(useRouteError());
  return (
    <main className="flex min-h-dvh flex-col bg-background">
      <EmptyState
        tone="error"
        icon={CircleAlert}
        title="這個畫面出了問題"
        description="重新載入通常就會好。你的課程和筆記都還在，還沒儲存的筆記會在重新載入後還原。"
        action={
          <>
            <RetryButton label="重新載入" onClick={() => location.reload()} />
            <Button
              variant="ghost"
              onClick={() => location.assign(siteUrl("/"))}
            >
              回到課程列表
            </Button>
          </>
        }
      />
    </main>
  );
}
