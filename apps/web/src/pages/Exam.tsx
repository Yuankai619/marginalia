import { CircleAlert, Languages } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { Link, Navigate, useParams } from "react-router-dom";
import { AppShell } from "@/components/AppShell";
import { JobCard } from "@/components/course/JobCard";
import { ExamSetup } from "@/components/exam/ExamSetup";
import { Handout } from "@/components/exam/Handout";
import { QuizView } from "@/components/exam/Quiz";
import { Button, ButtonLink } from "@/components/ui/button";
import { EmptyState, LoadingState, RetryButton } from "@/components/ui/states";
import type { ImageSource } from "@/lib/assets";
import { data } from "@/lib/data";
import type { ExamDetail } from "@/lib/exam-types";
import { useT } from "@/lib/i18n";
import { jobFinished } from "@/lib/job-view";
import type { CourseDetail } from "@/lib/types";
import { useJobs } from "@/lib/use-jobs";
import { useTitle } from "@/lib/use-title";
import { cn, errorMessage } from "@/lib/utils";

const TABS = ["setup", "handout", "quiz"] as const;
type Tab = (typeof TABS)[number];

/** One exam: setup (local only), the cram handout and the mock exam (docs/architecture.md, Exam prep). */
export function Exam() {
  const { courseId = "", examId = "", tab } = useParams();
  const { t, lang, toggle } = useT();
  const [course, setCourse] = useState<CourseDetail | null>(null);
  const [exam, setExam] = useState<ExamDetail | null>(null);
  const [error, setError] = useState<string | null>(null);
  const source = useMemo<ImageSource>(
    () => ({
      courseId,
      examId,
      // The static site has slide images only for exported decks; elsewhere show the caption.
      decks: data.editable ? undefined : course?.decks.map((deck) => deck.id),
    }),
    [courseId, examId, course],
  );
  const refresh = useCallback(
    () => data.exam(courseId, examId).then(setExam),
    [courseId, examId],
  );
  const load = useCallback(() => {
    setExam(null);
    setError(null);
    Promise.all([data.course(courseId).then(setCourse), refresh()]).catch(
      (reason) => setError(errorMessage(reason)),
    );
  }, [courseId, refresh]);
  useEffect(load, [load]);
  // Kept here, not in the setup tab: the job goes on while the reader is on another tab.
  const { jobs, finished, start, cancel } = useJobs(courseId, () =>
    refresh().catch(() => undefined),
  );
  const [dismissed, setDismissed] = useState<string[]>([]);
  const mine = jobs.filter(
    (job) => job.kind === "exam" && job.params?.options?.exam === examId,
  );
  const newest = mine.at(0);
  const job =
    newest &&
    !dismissed.includes(newest.id) &&
    (!jobFinished(newest) ||
      finished.includes(newest.id) ||
      newest.state === "failed")
      ? newest
      : null;
  const running = mine.some((item) => !jobFinished(item));
  useTitle(exam?.exam.title, course?.info.title);

  const base = `/c/${encodeURIComponent(courseId)}/exam/${encodeURIComponent(examId)}`;
  const tabs = TABS.filter((name) => data.editable || name !== "setup");
  if (exam && !tab)
    return (
      <Navigate
        replace
        to={`${base}/${exam.handout.length || !data.editable ? "handout" : "setup"}`}
      />
    );
  const current: Tab = tabs.includes(tab as Tab) ? (tab as Tab) : "handout";
  const label = { setup: t.tabSetup, handout: t.tabHandout, quiz: t.tabQuiz };

  return (
    <AppShell
      readOnly={!data.editable}
      crumbs={[
        {
          label: course?.info.title ?? "…",
          to: `/c/${encodeURIComponent(courseId)}`,
        },
        { label: exam?.exam.title ?? t.examPrep },
      ]}
      actions={
        <Button variant="ghost" size="sm" onClick={toggle}>
          <Languages /> {t.language}
        </Button>
      }
    >
      {error ? (
        <EmptyState
          tone="error"
          icon={CircleAlert}
          title={t.openFailed}
          description={error}
          action={
            <>
              <RetryButton label={t.tryAgain} onClick={load} />
              <ButtonLink
                variant="ghost"
                to={`/c/${encodeURIComponent(courseId)}`}
              >
                {t.backToCourse}
              </ButtonLink>
            </>
          }
        />
      ) : !exam || !course ? (
        <LoadingState label={t.loading} />
      ) : (
        <div lang={lang} className="flex flex-1 flex-col">
          <h1 className="sr-only">{exam.exam.title}</h1>
          <nav
            aria-label={exam.exam.title}
            className="sticky top-12 z-20 flex gap-1 border-b border-hairline bg-background/90 px-3 backdrop-blur-md sm:px-6"
          >
            {tabs.map((name) => (
              <Link
                key={name}
                to={`${base}/${name}`}
                aria-current={current === name ? "page" : undefined}
                className={cn(
                  "-mb-px border-b-2 px-3 py-2.5 pointer-coarse:py-3 text-[0.84375rem] outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring/40",
                  current === name
                    ? "border-brand font-medium text-foreground"
                    : "border-transparent text-muted-foreground hover:text-foreground",
                )}
              >
                {label[name]}
              </Link>
            ))}
          </nav>
          {job && (
            <div className="mx-auto w-full max-w-4xl px-4 pt-5 sm:px-6">
              <JobCard
                job={job}
                labels={{
                  title: (item) =>
                    item.state === "done"
                      ? t.generated
                      : item.state === "failed"
                        ? t.generateFailed
                        : item.state === "cancelled"
                          ? t.generateCancelled
                          : t.generating,
                  cancel: t.cancel,
                  retry: t.tryAgain,
                  close: t.close,
                  cancelled: t.cancelledHint,
                  startFailed: t.startFailed,
                }}
                onCancel={() => cancel(job.id)}
                onRetry={async () => {
                  await start({ kind: "exam", options: job.params?.options });
                }}
                onDismiss={() => setDismissed((old) => [...old, job.id])}
              >
                {/* Also says when the handout was left alone because of the user's own changes. */}
                <p className="mt-0.5 ml-6.5 text-[0.78125rem] text-muted-foreground">
                  {job.message}
                </p>
                <div className="mt-3 ml-6.5 flex flex-wrap gap-2">
                  {(["handout", "quiz"] as const)
                    .filter(
                      (name) =>
                        name !== current &&
                        (name === "quiz" ? exam.quiz : exam.handout.length),
                    )
                    .map((name) => (
                      <ButtonLink
                        key={name}
                        variant="outline"
                        size="sm"
                        to={`${base}/${name}`}
                      >
                        {label[name]}
                      </ButtonLink>
                    ))}
                </div>
              </JobCard>
            </div>
          )}
          {current === "setup" ? (
            <ExamSetup
              courseId={courseId}
              course={course}
              detail={exam}
              onChange={setExam}
              onRefresh={refresh}
              onStart={start}
              running={running}
            />
          ) : current === "handout" ? (
            <Handout
              courseId={courseId}
              course={course}
              detail={exam}
              source={source}
              version={finished.length}
              setupPath={`${base}/setup`}
            />
          ) : (
            <QuizView
              courseId={courseId}
              detail={exam}
              source={source}
              setupPath={`${base}/setup`}
            />
          )}
        </div>
      )}
    </AppShell>
  );
}
