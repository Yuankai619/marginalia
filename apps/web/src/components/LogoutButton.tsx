import { LogOut } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Hint } from "@/components/ui/tooltip";
import { data } from "@/lib/data";
import { loginEnabled, logout } from "@/lib/session";
import { errorMessage } from "@/lib/utils";

/** Only shown when the backend asks for a login. */
export function LogoutButton() {
  const [shown, setShown] = useState(false);
  useEffect(() => {
    if (data.mode === "local") loginEnabled().then(setShown, () => {});
  }, []);
  if (!shown) return null;
  return (
    <Hint label="登出">
      <Button
        variant="ghost"
        size="icon-sm"
        aria-label="登出"
        onClick={() =>
          logout().catch((error) => toast.error(errorMessage(error)))
        }
      >
        <LogOut />
      </Button>
    </Hint>
  );
}
