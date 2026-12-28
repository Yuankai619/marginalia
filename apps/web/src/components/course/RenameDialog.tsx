import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { Field } from "@/components/ui/input";
import { errorMessage } from "@/lib/utils";

/** Edits one or two short texts (a title, and a course's subtitle). Errors stay next to the fields. */
export function RenameDialog({
  open,
  onClose,
  heading,
  label,
  value,
  second,
  onSave,
}: {
  open: boolean;
  onClose: () => void;
  heading: string;
  label: string;
  value: string;
  second?: { label: string; value: string };
  onSave: (value: string, second: string) => Promise<unknown>;
}) {
  const [first, setFirst] = useState(value);
  const [other, setOther] = useState(second?.value ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: start from the saved text once per opening
  useEffect(() => {
    if (!open) return;
    setFirst(value);
    setOther(second?.value ?? "");
    setError(null);
  }, [open]);
  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!first.trim() || busy) return;
    setBusy(true);
    setError(null);
    try {
      await onSave(first.trim(), other.trim());
      onClose();
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogContent>
        <form onSubmit={submit} className="grid gap-4">
          <DialogTitle>{heading}</DialogTitle>
          <Field
            label={label}
            value={first}
            maxLength={200}
            autoFocus
            error={error}
            onChange={(event) => setFirst(event.target.value)}
          />
          {second && (
            <Field
              label={second.label}
              value={other}
              maxLength={200}
              onChange={(event) => setOther(event.target.value)}
            />
          )}
          <div className="flex justify-end gap-2">
            <Button type="button" variant="ghost" onClick={onClose}>
              取消
            </Button>
            <Button type="submit" disabled={!first.trim() || busy}>
              {busy ? "儲存中…" : "儲存"}
            </Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}
