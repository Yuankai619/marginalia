// Replaces apps/web/src/components/ui/menu.tsx. Of the actions behind a「⋯」, only the export works without the server.
import { Download } from "lucide-react";
import { type ComponentProps, isValidElement } from "react";
import * as app from "@/components/ui/menu";

export * from "@/components/ui/menu";

export function MoreMenu(props: ComponentProps<typeof app.MoreMenu>) {
  const actions = props.actions.filter(
    ({ icon }) => isValidElement(icon) && icon.type === Download,
  );
  return actions.length ? <app.MoreMenu {...props} actions={actions} /> : null;
}
