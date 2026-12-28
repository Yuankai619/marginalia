import { useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { exportUrl } from "@/lib/adapter";
import { data } from "@/lib/data";
import { cn, errorMessage } from "@/lib/utils";

/** Downloads a finished export, or says why not: it expires once the course no longer matches what it published. */
export async function downloadSite(courseId: string, job: string) {
  try {
    const { latest } = await data.exportInfo(courseId);
    if (latest?.job !== job) {
      toast.error("這份網站已經過期", {
        description: "匯出之後課程內容改過，請重新匯出。",
      });
      return;
    }
    const link = document.createElement("a");
    link.href = exportUrl(courseId, job);
    link.download = "";
    document.body.append(link);
    link.click();
    link.remove();
  } catch (error) {
    toast.error("無法下載", { description: errorMessage(error) });
  }
}

export function DownloadSite({
  courseId,
  job,
  className,
}: {
  courseId: string;
  job: string;
  className?: string;
}) {
  const [busy, setBusy] = useState(false);
  return (
    <Button
      type="button"
      variant="outline"
      size="sm"
      disabled={busy}
      className={cn(className)}
      onClick={async () => {
        setBusy(true);
        await downloadSite(courseId, job);
        setBusy(false);
      }}
    >
      下載網站（ZIP）
    </Button>
  );
}
