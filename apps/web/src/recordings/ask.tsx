import type * as React from "react";
import { useState } from "react";
import { ConfirmDialog } from "@/components/ui/confirm";

type Question = {
  title: string;
  description?: React.ReactNode;
  confirm: string;
  danger?: boolean;
};

/** A question in the middle of a step: `await ask(…)` is true once the user agrees. Render `dialog` somewhere. */
export function useAsk() {
  const [open, setOpen] = useState(false);
  const [question, setQuestion] = useState<
    (Question & { answer: (yes: boolean) => void }) | null
  >(null);
  const ask = (next: Question) =>
    new Promise<boolean>((answer) => {
      setQuestion({ ...next, answer });
      setOpen(true);
    });
  const settle = (yes: boolean) => {
    setOpen(false);
    question?.answer(yes);
  };
  const dialog = question && (
    <ConfirmDialog
      open={open}
      onClose={() => settle(false)}
      onDone={() => {}}
      title={question.title}
      description={question.description}
      confirm={question.confirm}
      danger={question.danger}
      onConfirm={() => settle(true)}
    />
  );
  return { ask, dialog };
}
