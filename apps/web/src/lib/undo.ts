import { toast } from "sonner";
import { data } from "./data";
import { errorMessage } from "./utils";

/** Says what was deleted and offers to put it back. */
export function toastDeleted(
  title: string,
  token: string,
  onRestored: () => void,
) {
  toast(`已刪除「${title}」`, {
    duration: 10_000,
    action: {
      label: "復原",
      onClick: async () => {
        try {
          await data.restore(token);
          onRestored();
          toast.success(`已復原「${title}」`);
        } catch (error) {
          toast.error("復原失敗", { description: errorMessage(error) });
        }
      },
    },
  });
}
