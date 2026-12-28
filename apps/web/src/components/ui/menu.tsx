import { Menu as MenuPrimitive } from "@base-ui/react/menu";
import { Ellipsis } from "lucide-react";
import type * as React from "react";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

export type MenuAction = {
  label: string;
  icon?: React.ReactNode;
  onSelect: () => void;
  danger?: boolean;
  disabled?: boolean;
};

/** A「⋯」button with the less common actions for one item. `label` names the item for screen readers. */
export function MoreMenu({
  label,
  actions,
  className,
}: {
  label: string;
  actions: MenuAction[];
  className?: string;
}) {
  return (
    <MenuPrimitive.Root modal={false}>
      <MenuPrimitive.Trigger
        render={
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={label}
            className={className}
          />
        }
      >
        <Ellipsis />
      </MenuPrimitive.Trigger>
      <MenuPrimitive.Portal>
        <MenuPrimitive.Positioner
          align="end"
          sideOffset={4}
          collisionPadding={8}
          className="isolate z-50"
        >
          <MenuPrimitive.Popup className="min-w-40 origin-(--transform-origin) rounded-[8px] border border-border bg-popover p-1 text-foreground shadow-floating outline-none transition-[scale,opacity] data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0">
            {actions.map((action) => (
              <MenuPrimitive.Item
                key={action.label}
                disabled={action.disabled}
                onClick={action.onSelect}
                className={cn(
                  "flex cursor-default items-center gap-2 rounded-[5px] px-2.5 py-1.5 text-[0.8125rem] outline-none select-none data-disabled:opacity-45 data-highlighted:bg-muted pointer-coarse:py-2.5 [&_svg]:size-3.5 [&_svg]:shrink-0",
                  action.danger && "text-destructive",
                )}
              >
                {action.icon}
                {action.label}
              </MenuPrimitive.Item>
            ))}
          </MenuPrimitive.Popup>
        </MenuPrimitive.Positioner>
      </MenuPrimitive.Portal>
    </MenuPrimitive.Root>
  );
}
