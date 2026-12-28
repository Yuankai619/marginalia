import type * as React from "react";
import { cn } from "@/lib/utils";

/** A labelled single-line field; `error` is announced and tied to the input. */
export function Field({
  label,
  error,
  hint,
  className,
  ...props
}: React.ComponentProps<"input"> & {
  label: string;
  error?: string | null;
  hint?: string;
}) {
  return (
    <label className="grid gap-1.5 text-[0.78125rem] font-medium">
      {label}
      <input
        aria-invalid={error ? true : undefined}
        className={cn(
          "h-9 min-w-0 rounded-[6px] border bg-background px-3 text-[0.875rem] font-normal outline-none pointer-coarse:h-11 focus-visible:border-foreground/40 focus-visible:ring-2 focus-visible:ring-ring/30",
          error ? "border-destructive" : "border-border",
          className,
        )}
        {...props}
      />
      {error ? (
        <span role="alert" className="font-normal text-destructive">
          {error}
        </span>
      ) : (
        hint && (
          <span className="font-normal text-muted-foreground">{hint}</span>
        )
      )}
    </label>
  );
}
