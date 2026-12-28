import { GraduationCap, Pencil, Plus, Trash2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { RenameDialog } from "@/components/course/RenameDialog";
import { Button } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { Field } from "@/components/ui/input";
import { MoreMenu } from "@/components/ui/menu";
import { EmptyState, RetryButton } from "@/components/ui/states";
import { data } from "@/lib/data";
import type { ExamSummary } from "@/lib/exam-types";
import { useT } from "@/lib/i18n";
import { toastDeleted } from "@/lib/undo";
import { errorMessage } from "@/lib/utils";

/** The course page's「考前複習」section: one card per exam, plus creating one in local mode. */
export function ExamList({
  courseId,
  version,
  onChange,
}: {
  courseId: string;
  /** Changes when exams may have changed elsewhere (a finished job, something restored). */
  version: number;
  onChange: () => void;
}) {
  const { t } = useT();
  const navigate = useNavigate();
  const [exams, setExams] = useState<ExamSummary[] | null>(null);
  const [creating, setCreating] = useState(false);
  const [title, setTitle] = useState("");
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<ExamSummary | null>(null);
  const [deleting, setDeleting] = useState<ExamSummary | null>(null);
  const load = useCallback(() => {
    data.exams(courseId).then(
      (next) => {
        setExams(next);
        setFailed(false);
      },
      () => setFailed(true),
    );
  }, [courseId]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: version asks for a fresh list
  useEffect(load, [load, version]);
  if (failed && !exams)
    return (
      <EmptyState
        tone="error"
        title={t.examsFailed}
        className="py-10"
        action={<RetryButton label={t.tryAgain} onClick={load} />}
      />
    );
  if (exams === null || (!exams.length && !data.editable)) return null;
  const base = `/c/${encodeURIComponent(courseId)}/exam`;
  const create = async () => {
    if (!title.trim() || busy) return;
    setBusy(true);
    setError(null);
    try {
      const exam = await data.createExam(courseId, title.trim());
      navigate(`${base}/${encodeURIComponent(exam.id)}/setup`);
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section aria-labelledby="exams-title">
      <div className="mb-3 flex items-center gap-2">
        <h2 id="exams-title" className="text-[0.9375rem] font-semibold">
          {t.examPrep}
        </h2>
        {data.editable && (
          <Button
            variant="outline"
            size="sm"
            className="ml-auto"
            onClick={() => setCreating(true)}
          >
            <Plus /> {t.newExam}
          </Button>
        )}
      </div>
      {exams.length ? (
        <ul className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
          {exams.map((exam) => (
            <li key={exam.id} className="relative">
              <Link
                to={`${base}/${encodeURIComponent(exam.id)}`}
                className="flex items-center gap-3 rounded-[10px] border border-border bg-card p-3.5 pr-12 shadow-edge outline-none transition-[border-color,box-shadow] hover:border-foreground/20 hover:shadow-floating focus-visible:ring-2 focus-visible:ring-ring/40"
              >
                <span className="grid size-9 shrink-0 place-items-center rounded-[8px] bg-brand-soft text-brand">
                  <GraduationCap className="size-4.5" aria-hidden />
                </span>
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-[0.875rem] font-medium">
                    {exam.title}
                  </span>
                  <span className="flex gap-x-3 text-[0.75rem] text-muted-foreground">
                    {exam.sectionCount || exam.questionCount ? (
                      <>
                        <span>{t.sections(exam.sectionCount)}</span>
                        <span>{t.questions(exam.questionCount)}</span>
                      </>
                    ) : (
                      t.noHandout
                    )}
                  </span>
                </span>
              </Link>
              {data.editable && (
                <MoreMenu
                  label={t.moreActions(exam.title)}
                  className="absolute top-1/2 right-2 -translate-y-1/2"
                  actions={[
                    {
                      label: t.rename,
                      icon: <Pencil />,
                      onSelect: () => setRenaming(exam),
                    },
                    {
                      label: t.delete,
                      icon: <Trash2 />,
                      danger: true,
                      onSelect: () => setDeleting(exam),
                    },
                  ]}
                />
              )}
            </li>
          ))}
        </ul>
      ) : (
        <EmptyState
          className="rounded-[10px] border border-dashed border-border py-10"
          icon={GraduationCap}
          title={t.noExams}
          description={t.examPrepHint}
        />
      )}
      <Dialog open={creating} onOpenChange={setCreating}>
        <DialogContent>
          <form
            className="grid gap-4"
            onSubmit={(event) => {
              event.preventDefault();
              void create();
            }}
          >
            <div className="grid gap-1.5">
              <DialogTitle>{t.newExam}</DialogTitle>
              <DialogDescription>{t.examPrepHint}</DialogDescription>
            </div>
            <Field
              label={t.examTitle}
              autoFocus
              maxLength={200}
              value={title}
              error={error}
              onChange={(event) => setTitle(event.target.value)}
              placeholder={t.examTitlePlaceholder}
            />
            <div className="flex justify-end gap-2">
              <Button
                type="button"
                variant="ghost"
                onClick={() => setCreating(false)}
              >
                {t.cancel}
              </Button>
              <Button type="submit" disabled={!title.trim() || busy}>
                {t.create}
              </Button>
            </div>
          </form>
        </DialogContent>
      </Dialog>
      <RenameDialog
        open={renaming !== null}
        onClose={() => setRenaming(null)}
        heading={t.rename}
        label={t.examTitle}
        value={renaming?.title ?? ""}
        onSave={async (next) => {
          if (renaming)
            await data.updateExam(courseId, renaming.id, { title: next });
          load();
        }}
      />
      <ConfirmDialog
        open={deleting !== null}
        onClose={() => setDeleting(null)}
        title={t.deleteExam(deleting?.title ?? "")}
        description={t.deleteExamHint}
        confirm={t.delete}
        cancel={t.cancel}
        danger
        onConfirm={async () => {
          if (!deleting) return;
          const { trash } = await data.deleteExam(courseId, deleting.id);
          toastDeleted(deleting.title, trash, onChange);
          onChange();
        }}
      />
    </section>
  );
}
