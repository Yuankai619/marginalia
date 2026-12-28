import {
  CircleAlert,
  CircleCheck,
  CircleX,
  ClipboardList,
  History,
  LoaderCircle,
  RotateCcw,
  Timer,
} from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { toast } from "sonner";
import { ConnectDialog } from "@/components/agent/ConnectDialog";
import { ModelMenu } from "@/components/agent/ModelMenu";
import { useAgentChoice } from "@/components/agent/use-chat";
import { Markdown } from "@/components/Markdown";
import { Badge } from "@/components/ui/badge";
import { Button, ButtonLink } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { EmptyState, LoadingState, RetryButton } from "@/components/ui/states";
import { HttpError } from "@/lib/adapter";
import type { ImageSource } from "@/lib/assets";
import { data } from "@/lib/data";
import { SUBJECTIVE } from "@/lib/exam-grade";
import type {
  Answer,
  Attempt,
  AttemptSummary,
  ExamDetail,
  Grading,
  Question,
  Quiz,
  ResultStatus,
} from "@/lib/exam-types";
import { type Strings, useT } from "@/lib/i18n";
import { cn, errorMessage } from "@/lib/utils";

type AgentChoice = ReturnType<typeof useAgentChoice>;
type Draft = {
  hash: string;
  answers: Record<string, Answer>;
  startedAt: string;
  timer: boolean;
  /** When the countdown was switched on. */
  timerAt?: string;
};

/** By the exam's own id: another exam made later under the same name must not find these answers. */
const draftKey = (exam: string) => `marginalia:exam-draft:${exam}`;
function loadDraft(exam: string, oldName: string, hash: string): Draft {
  // Answers from before exams had ids of their own are under the name; they are moved with the first change.
  for (const key of [draftKey(exam), draftKey(oldName)])
    try {
      const value = JSON.parse(localStorage.getItem(key) ?? "null");
      if (value?.hash === hash && value.answers) return value;
    } catch {}
  return {
    hash,
    answers: {},
    startedAt: new Date().toISOString(),
    timer: false,
  };
}

const answered = (value: Answer | undefined) =>
  Array.isArray(value)
    ? value.some((v) => v.trim())
    : typeof value === "string" && value.trim() !== "";

const TONES: Record<
  ResultStatus,
  "success" | "warning" | "danger" | "neutral" | "brand"
> = {
  correct: "success",
  partial: "warning",
  incorrect: "danger",
  blank: "neutral",
  pending: "brand",
};

const when = (value: string, lang: string) =>
  new Date(value).toLocaleString(lang, {
    dateStyle: "medium",
    timeStyle: "short",
  });

/** `{{n}}` blanks shown as numbered gaps; the inputs sit under the prompt. */
const showBlanks = (prompt: string) =>
  prompt.replace(/\{\{(\d+)\}\}/g, (_, n) => ` **(${n})** ＿＿＿ `);

const clock = (seconds: number) => {
  const s = Math.max(0, Math.floor(seconds));
  const h = Math.floor(s / 3600);
  const mm = String(Math.floor((s % 3600) / 60)).padStart(2, "0");
  const ss = String(s % 60).padStart(2, "0");
  return h ? `${h}:${mm}:${ss}` : `${mm}:${ss}`;
};

/** The mock exam: answer like an online test, then 對答案 to see mistakes, solutions and agent grading. */
export function QuizView({
  courseId,
  detail,
  source,
  setupPath,
}: {
  courseId: string;
  detail: ExamDetail;
  source: ImageSource;
  setupPath: string;
}) {
  const { t } = useT();
  const examId = detail.exam.id;
  const oldName = `${courseId}:${examId}`;
  const examKey = detail.exam.uid ?? oldName;
  const [quiz, setQuiz] = useState<Quiz | null | undefined>(undefined);
  const [error, setError] = useState<string | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [attempt, setAttempt] = useState<Attempt | null>(null);
  const [history, setHistory] = useState<AttemptSummary[]>([]);
  const [submitting, setSubmitting] = useState(false);
  const [onlyWrong, setOnlyWrong] = useState(false);
  // The quiz was regenerated after this page loaded it: answers no longer match the questions on the server.
  const [refused, setRefused] = useState(false);
  // The hash the exam page knew when these questions were loaded; a different one later means a new quiz.
  const known = detail.quiz?.hash;
  const [loadedWith, setLoadedWith] = useState(known);
  const [confirming, setConfirming] = useState(false);
  // In the address, so a reload or a shared link opens the same past attempt.
  const [params, setParams] = useSearchParams();
  const attemptId = params.get("attempt");
  const openAttempt = (id: string | null) => {
    setParams(id ? { attempt: id } : {}, { preventScrollReset: true });
    window.scrollTo({ top: 0 });
  };
  const agent = useAgentChoice(data);

  const load = useCallback(() => {
    setQuiz(undefined);
    setRefused(false);
    setError(null);
    data.quiz(courseId, examId).then(
      (value) => {
        setQuiz(value);
        if (value) setDraft(loadDraft(examKey, oldName, value.hash));
      },
      (reason) => setError(errorMessage(reason)),
    );
    data.attempts(courseId, examId).then(setHistory, () => setHistory([]));
  }, [courseId, examId, examKey, oldName]);
  useEffect(load, [load]);
  useEffect(() => {
    if (!attemptId) {
      setAttempt(null);
      setOnlyWrong(false);
      return;
    }
    if (attempt?.id === attemptId) return;
    let current = true;
    data.attempt(courseId, examId, attemptId).then(
      (value) => current && setAttempt(value),
      (reason) => {
        if (!current) return;
        toast.error(t.attemptFailed, { description: errorMessage(reason) });
        setParams({}, { replace: true });
      },
    );
    return () => {
      current = false;
    };
  }, [attemptId, attempt, courseId, examId, setParams, t]);
  // The page learns of a regenerated quiz when its job ends. Nothing answered yet: just show the new questions.
  const outdated =
    refused || (!!quiz && known !== loadedWith && known !== quiz.hash);
  const untouched = !Object.values(draft?.answers ?? {}).some(answered);
  useEffect(() => {
    if (!outdated || !untouched || refused) return;
    setLoadedWith(known);
    load();
  }, [outdated, untouched, refused, known, load]);
  useEffect(() => {
    if (!draft) return;
    try {
      localStorage.setItem(draftKey(examKey), JSON.stringify(draft));
      if (examKey !== oldName) localStorage.removeItem(draftKey(oldName));
    } catch {}
  }, [draft, examKey, oldName]);

  if (error)
    return (
      <EmptyState
        tone="error"
        icon={CircleAlert}
        title={t.quizFailed}
        description={error}
        action={<RetryButton label={t.tryAgain} onClick={load} />}
      />
    );
  if (quiz === undefined || (attemptId && !attempt))
    return <LoadingState label={t.loading} />;
  if (!quiz || !draft)
    return (
      <EmptyState
        icon={ClipboardList}
        title={t.noQuiz}
        action={
          data.editable && <ButtonLink to={setupPath}>{t.goSetup}</ButtonLink>
        }
        className="py-16"
      />
    );

  // A past attempt shows the questions it answered: regenerated quizzes reuse ids q1, q2, ….
  const questions = attempt
    ? (attempt.questions ??
      (attempt.quizHash === quiz.hash ? quiz.questions : []))
    : quiz.questions;
  const missing = questions.filter((q) => !answered(draft.answers[q.id]));
  const count = questions.length - missing.length;
  const limit = (detail.exam.options?.minutes ?? 60) * 60;
  const setAnswer = (id: string, value: Answer) =>
    setDraft({ ...draft, answers: { ...draft.answers, [id]: value } });

  const submit = async () => {
    setSubmitting(true);
    try {
      const result = await data.submitAttempt(courseId, examId, quiz, {
        answers: draft.answers,
        startedAt: draft.startedAt,
        durationSec: Math.round(
          (Date.now() - Date.parse(draft.startedAt)) / 1000,
        ),
      });
      setAttempt(result);
      setHistory((old) => [
        summary(result),
        ...old.filter((a) => a.id !== result.id),
      ]);
      // Handed in: the next try starts from an empty paper.
      setDraft({
        hash: quiz.hash,
        answers: {},
        startedAt: new Date().toISOString(),
        timer: false,
      });
      openAttempt(result.id);
    } catch (reason) {
      if (reason instanceof HttpError && reason.status === 409) {
        setRefused(true);
        window.scrollTo({ top: 0 });
      } else toast.error(t.submitFailed, { description: errorMessage(reason) });
    } finally {
      setSubmitting(false);
    }
  };
  const review = attempt !== null;
  const stale = review && attempt.quizHash !== quiz.hash && !attempt.questions;
  const shown =
    review && onlyWrong
      ? questions.filter((q) => attempt.results[q.id]?.status !== "correct")
      : questions;
  const pending =
    review &&
    questions.some((q) => attempt.results[q.id]?.status === "pending");

  return (
    <div className="mx-auto grid w-full max-w-3xl gap-4 px-4 pb-28 pt-6 sm:px-6 sm:pt-8">
      {outdated && !review && (
        <section
          role="alert"
          className="flex flex-wrap items-center gap-3 rounded-[10px] border border-warning/50 bg-warning/10 p-4 text-[0.84375rem]"
        >
          <span className="min-w-0 flex-1 basis-64">{t.quizOutdated}</span>
          <Button
            size="sm"
            onClick={() => {
              setLoadedWith(known);
              load();
            }}
          >
            <RotateCcw /> {t.reloadQuiz}
          </Button>
        </section>
      )}
      {review ? (
        <section className="rounded-[10px] border border-border bg-card p-4 shadow-edge sm:p-5">
          <div className="flex flex-wrap items-end gap-x-4 gap-y-2">
            <div>
              <p className="text-[0.78125rem] text-muted-foreground">
                {t.score}
              </p>
              <p className="nums text-[1.875rem] font-semibold tracking-tight">
                {attempt.score}
                <span className="text-[1rem] font-normal text-muted-foreground">
                  {" "}
                  / {attempt.maxScore}
                </span>
              </p>
            </div>
            <div className="flex flex-wrap gap-1.5">
              {(
                ["correct", "partial", "incorrect", "blank", "pending"] as const
              ).map((status) => {
                const n = questions.filter(
                  (q) => attempt.results[q.id]?.status === status,
                ).length;
                return n ? (
                  <Badge key={status} tone={TONES[status]}>
                    {t.status[status]} {n}
                  </Badge>
                ) : null;
              })}
            </div>
            <div className="ml-auto flex gap-2">
              <Button
                variant={onlyWrong ? "default" : "outline"}
                size="sm"
                aria-pressed={onlyWrong}
                onClick={() => setOnlyWrong(!onlyWrong)}
              >
                {t.onlyWrong}
              </Button>
              <Button
                variant="outline"
                size="sm"
                onClick={() => openAttempt(null)}
              >
                <RotateCcw /> {untouched ? t.retry : t.backToAnswering}
              </Button>
            </div>
          </div>
          {pending && (
            <p className="mt-3 text-[0.78125rem] text-muted-foreground">
              {data.editable ? t.pendingNote : t.pendingStatic}
            </p>
          )}
          {stale && (
            <p className="mt-3 text-[0.78125rem] text-warning">
              {t.quizChanged}
            </p>
          )}
        </section>
      ) : (
        <div className="flex flex-wrap items-center gap-x-4 gap-y-2 text-[0.78125rem] text-muted-foreground">
          <span>{t.questions(questions.length)}</span>
          <span>
            {t.points(questions.reduce((sum, q) => sum + q.points, 0))}
          </span>
          {history.length > 0 && (
            <HistoryMenu t={t} history={history} onOpen={openAttempt} />
          )}
        </div>
      )}
      <ol className="grid gap-4">
        {shown.map((question) => (
          <li key={question.id}>
            <QuestionCard
              number={questions.indexOf(question) + 1}
              question={question}
              answer={
                review
                  ? attempt.answers[question.id]
                  : draft.answers[question.id]
              }
              onAnswer={(value) => setAnswer(question.id, value)}
              attempt={review ? attempt : null}
              canGrade={data.editable && review && !stale}
              onGraded={(next) => {
                setAttempt(next);
                setHistory((old) =>
                  old.map((item) =>
                    item.id === next.id ? summary(next) : item,
                  ),
                );
              }}
              courseId={courseId}
              examId={examId}
              source={source}
              agent={agent}
            />
          </li>
        ))}
      </ol>
      {!review && (
        <div className="fixed inset-x-0 bottom-0 z-20 border-t border-hairline bg-background/95 pb-[env(safe-area-inset-bottom)] backdrop-blur-md">
          <div className="mx-auto flex max-w-3xl flex-wrap items-center gap-x-3 gap-y-2 px-4 py-2.5 sm:px-6">
            <Popover>
              <PopoverTrigger
                render={
                  <Button variant="outline" size="sm" className="nums">
                    {t.answered(count, questions.length)}
                  </Button>
                }
              />
              <PopoverContent side="top" align="start" className="w-64">
                <p className="mb-2 text-[0.78125rem] font-medium">
                  {t.goToQuestion}
                </p>
                <ol className="grid grid-cols-6 gap-1.5">
                  {questions.map((question, index) => {
                    const done = !missing.includes(question);
                    return (
                      <li key={question.id}>
                        <a
                          href={`#q-${question.id}`}
                          aria-label={t.questionState(index + 1, done)}
                          onClick={(event) => {
                            event.preventDefault();
                            const card = document.getElementById(
                              `q-${question.id}`,
                            );
                            card?.scrollIntoView({ block: "start" });
                            card
                              ?.querySelector<HTMLElement>("input, textarea")
                              ?.focus({ preventScroll: true });
                          }}
                          className={cn(
                            "nums grid h-8 place-items-center rounded-[5px] border text-[0.78125rem] outline-none focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:h-9",
                            done
                              ? "border-brand bg-brand-soft font-medium text-brand"
                              : "border-border hover:bg-muted",
                          )}
                        >
                          {index + 1}
                        </a>
                      </li>
                    );
                  })}
                </ol>
              </PopoverContent>
            </Popover>
            <label className="flex items-center gap-1.5 text-[0.78125rem]">
              <input
                type="checkbox"
                className="size-3.5 accent-[var(--brand)]"
                checked={draft.timer}
                onChange={(event) => {
                  setDraft({
                    ...draft,
                    timer: event.target.checked,
                    timerAt: new Date().toISOString(),
                  });
                }}
              />
              <Timer className="size-3.5" aria-hidden /> {t.timer}
            </label>
            {draft.timer && (
              <Countdown
                startedAt={draft.timerAt ?? draft.startedAt}
                limit={limit}
                t={t}
              />
            )}
            <Button
              className="ml-auto"
              disabled={submitting || outdated}
              onClick={() =>
                missing.length ? setConfirming(true) : void submit()
              }
            >
              {submitting && <LoaderCircle className="animate-spin" />}
              {t.submit}
            </Button>
          </div>
        </div>
      )}
      <ConfirmDialog
        open={confirming}
        onClose={() => setConfirming(false)}
        title={t.submitConfirm(missing.length)}
        confirm={t.submitAnyway}
        cancel={t.backToAnswering}
        onConfirm={() => void submit()}
      />
    </div>
  );
}

const summary = ({ id, submittedAt, score, maxScore }: Attempt) => ({
  id,
  submittedAt,
  score,
  maxScore,
});

/** Its own component so the per-second tick re-renders only the clock, not every question. */
function Countdown({
  startedAt,
  limit,
  t,
}: {
  startedAt: string;
  limit: number;
  t: Strings;
}) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, []);
  const left = limit - (now - Date.parse(startedAt)) / 1000;
  return (
    <>
      <span
        role="timer"
        className={cn(
          "nums text-[0.8125rem] font-medium",
          left < 0 && "text-destructive",
        )}
      >
        {t.timeLeft} {clock(left)}
      </span>
      {left < 0 && (
        <span className="text-[0.75rem] text-destructive">{t.timeUp}</span>
      )}
    </>
  );
}

function HistoryMenu({
  t,
  history,
  onOpen,
}: {
  t: Strings;
  history: AttemptSummary[];
  onOpen: (id: string) => void;
}) {
  const { lang } = useT();
  const [open, setOpen] = useState(false);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger
        render={
          <Button variant="ghost" size="sm" className="ml-auto">
            <History /> {t.history} ({history.length})
          </Button>
        }
      />
      <PopoverContent align="end" className="w-72 p-1">
        <ul className="grid gap-0.5">
          {history.map((item) => (
            <li key={item.id}>
              <button
                type="button"
                onClick={() => {
                  setOpen(false);
                  onOpen(item.id);
                }}
                className="flex w-full items-center justify-between gap-3 rounded-[5px] px-2 py-1.5 text-left text-[0.78125rem] outline-none hover:bg-muted focus-visible:bg-muted pointer-coarse:py-2.5"
              >
                <span>{when(item.submittedAt, lang)}</span>
                <span className="nums font-medium">
                  {item.score} / {item.maxScore}
                </span>
              </button>
            </li>
          ))}
        </ul>
      </PopoverContent>
    </Popover>
  );
}

function AnswerInput({
  question,
  value,
  onChange,
  disabled,
  source,
  label,
}: {
  question: Question;
  value: Answer | undefined;
  onChange: (value: Answer) => void;
  disabled: boolean;
  source: ImageSource;
  /** Names the question for screen readers, which jump from field to field. */
  label: string;
}) {
  const { t } = useT();
  if (question.type === "choice") {
    const picked = Array.isArray(value) ? value : [];
    return (
      <fieldset className="grid gap-1.5" disabled={disabled}>
        <legend className="sr-only">{label}</legend>
        {question.multiple && (
          <p className="text-[0.75rem] text-muted-foreground">
            {t.choiceMultiple}
          </p>
        )}
        {question.options?.map((option) => {
          const checked = picked.includes(option.id);
          const right = disabled && question.answer?.includes(option.id);
          return (
            <label
              key={option.id}
              className={cn(
                "flex cursor-pointer items-start gap-2.5 rounded-[8px] border px-3 py-2.5 text-[0.875rem] transition-colors",
                right
                  ? "border-success bg-success/10"
                  : checked && disabled
                    ? "border-destructive bg-destructive/8"
                    : checked
                      ? "border-brand bg-brand-soft"
                      : "border-border",
                disabled ? "cursor-default" : !checked && "hover:bg-muted",
              )}
            >
              <input
                type={question.multiple ? "checkbox" : "radio"}
                name={`q-${question.id}`}
                className="mt-1 size-3.5 accent-[var(--brand)]"
                checked={checked}
                onChange={(event) =>
                  onChange(
                    question.multiple
                      ? event.target.checked
                        ? [...picked, option.id]
                        : picked.filter((id) => id !== option.id)
                      : [option.id],
                  )
                }
              />
              <span className="font-medium">{option.id}.</span>
              <Markdown
                markdown={option.text}
                source={source}
                variant="inline"
                className="min-w-0 flex-1"
              />
              {disabled && (right || checked) && (
                <span
                  className={cn(
                    "shrink-0 text-[0.75rem] font-medium",
                    right ? "text-success" : "text-destructive",
                  )}
                >
                  {right ? t.correctAnswer : t.yourPick}
                </span>
              )}
            </label>
          );
        })}
      </fieldset>
    );
  }
  if (question.type === "fill") {
    const values = Array.isArray(value) ? value : [];
    return (
      <div className="grid gap-2 sm:grid-cols-2">
        {question.blanks?.map((_, i) => (
          <label key={i} className="flex items-center gap-2 text-[0.8125rem]">
            <span className="nums w-7 shrink-0 font-medium">({i + 1})</span>
            <input
              aria-label={`${label} (${i + 1})`}
              value={values[i] ?? ""}
              disabled={disabled}
              onChange={(event) => {
                const next =
                  question.blanks?.map((__, j) => values[j] ?? "") ?? [];
                next[i] = event.target.value;
                onChange(next);
              }}
              className="h-9 min-w-0 flex-1 rounded-[6px] border border-border bg-background px-3 text-[0.875rem] outline-none focus-visible:border-foreground/40 disabled:opacity-80"
            />
          </label>
        ))}
      </div>
    );
  }
  return (
    <textarea
      value={typeof value === "string" ? value : ""}
      disabled={disabled}
      onChange={(event) => onChange(event.target.value)}
      placeholder={t.answerPlaceholder}
      rows={question.type === "essay" ? 9 : question.type === "calc" ? 7 : 5}
      aria-label={label}
      className="w-full rounded-[8px] border border-border bg-background px-3 py-2.5 text-[0.875rem] leading-relaxed outline-none focus-visible:border-foreground/40 disabled:opacity-80"
    />
  );
}

function correctBlanks(question: Question) {
  return (question.blanks ?? [])
    .map((accepted, i) => `(${i + 1}) ${accepted.join(" / ")}`)
    .join("　");
}

function QuestionCard({
  number,
  question,
  answer,
  onAnswer,
  attempt,
  canGrade,
  onGraded,
  courseId,
  examId,
  source,
  agent,
}: {
  number: number;
  question: Question;
  answer: Answer | undefined;
  onAnswer: (value: Answer) => void;
  attempt: Attempt | null;
  canGrade: boolean;
  onGraded: (attempt: Attempt) => void;
  courseId: string;
  examId: string;
  source: ImageSource;
  agent: AgentChoice;
}) {
  const { t } = useT();
  const result = attempt?.results[question.id];
  const subjective = SUBJECTIVE.has(question.type);
  return (
    <article
      id={`q-${question.id}`}
      aria-labelledby={`q-${question.id}-title`}
      className={cn(
        "scroll-mt-28 rounded-[10px] border bg-card p-4 shadow-edge sm:p-5",
        result?.status === "incorrect" || result?.status === "blank"
          ? "border-destructive/40"
          : result?.status === "partial"
            ? "border-warning/50"
            : "border-border",
      )}
    >
      <header className="mb-2.5 flex flex-wrap items-center gap-1.5">
        <h2
          id={`q-${question.id}-title`}
          className="nums mr-1 text-[0.875rem] font-semibold"
        >
          {number}.
        </h2>
        <Badge>{t.typeNames[question.type]}</Badge>
        {question.origin === "past" && (
          <Badge tone="warning">{t.pastTag}</Badge>
        )}
        {question.topic && (
          <span className="text-[0.75rem] text-muted-foreground">
            {question.topic}
          </span>
        )}
        <span className="ml-auto flex items-center gap-1.5 text-[0.75rem] text-muted-foreground">
          {result && (
            <Badge tone={TONES[result.status]}>
              {result.status === "correct" ? (
                <CircleCheck />
              ) : result.status === "incorrect" ? (
                <CircleX />
              ) : null}
              {t.status[result.status]}
            </Badge>
          )}
          <span className="nums">
            {result?.score != null ? `${result.score} / ` : ""}
            {t.points(question.points)}
          </span>
        </span>
      </header>
      <Markdown
        markdown={
          question.type === "fill"
            ? showBlanks(question.prompt)
            : question.prompt
        }
        source={source}
      />
      <div className="mt-3">
        <AnswerInput
          question={question}
          value={answer}
          onChange={onAnswer}
          disabled={attempt !== null}
          source={source}
          label={t.questionLabel(number)}
        />
      </div>
      {attempt && (
        <div className="mt-4 grid gap-3 border-t border-hairline pt-3">
          {question.type === "fill" && (
            <p className="text-[0.84375rem]">
              <span className="font-medium">{t.correctAnswer}：</span>
              {correctBlanks(question)}
            </p>
          )}
          {question.solution && (
            <div>
              <p className="mb-1 text-[0.78125rem] font-medium text-muted-foreground">
                {t.solution}
              </p>
              <Markdown markdown={question.solution} source={source} />
            </div>
          )}
          {question.rubric && question.rubric.length > 0 && (
            <div>
              <p className="mb-1 text-[0.78125rem] font-medium text-muted-foreground">
                {t.rubric}
              </p>
              <ul className="list-disc pl-5 text-[0.84375rem]">
                {question.rubric.map((item) => (
                  <li key={item.point}>
                    {item.point}（{t.points(item.points)}）
                  </li>
                ))}
              </ul>
            </div>
          )}
          {subjective && (
            <AgentGrading
              question={question}
              attempt={attempt}
              canGrade={canGrade}
              onGraded={onGraded}
              courseId={courseId}
              examId={examId}
              agent={agent}
            />
          )}
        </div>
      )}
    </article>
  );
}

function GradingView({ grading, n }: { grading: Grading; n: number }) {
  const { t, lang } = useT();
  return (
    <div className="rounded-[8px] border border-border bg-background p-3">
      <div className="flex flex-wrap items-center gap-2 text-[0.78125rem]">
        <span className="font-medium">{t.gradingN(n)}</span>
        <Badge tone={TONES[grading.verdict]}>{t.status[grading.verdict]}</Badge>
        <span className="nums font-medium">
          {grading.score} / {grading.maxScore}
        </span>
        <span className="ml-auto text-muted-foreground">
          {when(grading.createdAt, lang)}
        </span>
      </div>
      {grading.summary && (
        <p className="mt-2 text-[0.84375rem]">{grading.summary}</p>
      )}
      {grading.issues.length > 0 && (
        <div className="mt-2">
          <p className="text-[0.75rem] font-medium text-muted-foreground">
            {t.issues}
          </p>
          <ul className="mt-1 grid gap-1.5">
            {grading.issues.map((issue) => (
              <li
                key={`${issue.quote}-${issue.problem}`}
                className="rounded-[6px] bg-muted/60 px-2.5 py-2 text-[0.8125rem]"
              >
                {issue.quote && (
                  <q className="block text-muted-foreground">{issue.quote}</q>
                )}
                <span className="block">{issue.problem}</span>
                {issue.fix && (
                  <span className="block text-success">
                    {t.fix}：{issue.fix}
                  </span>
                )}
              </li>
            ))}
          </ul>
        </div>
      )}
      {grading.missing.length > 0 && (
        <div className="mt-2">
          <p className="text-[0.75rem] font-medium text-muted-foreground">
            {t.missing}
          </p>
          <ul className="list-disc pl-5 text-[0.8125rem]">
            {grading.missing.map((item) => (
              <li key={item}>{item}</li>
            ))}
          </ul>
        </div>
      )}
      <details className="mt-2 text-[0.78125rem]">
        <summary className="cursor-pointer text-muted-foreground">
          {t.yourAnswer}
        </summary>
        <p className="mt-1 whitespace-pre-wrap">{grading.answer}</p>
      </details>
    </div>
  );
}

function AgentGrading({
  question,
  attempt,
  canGrade,
  onGraded,
  courseId,
  examId,
  agent,
}: {
  question: Question;
  attempt: Attempt;
  canGrade: boolean;
  onGraded: (attempt: Attempt) => void;
  courseId: string;
  examId: string;
  agent: AgentChoice;
}) {
  const { t } = useT();
  const [connecting, setConnecting] = useState(false);
  const gradings = attempt.gradings[question.id] ?? [];
  const original = attempt.answers[question.id];
  const latest =
    gradings.at(-1)?.answer ?? (typeof original === "string" ? original : "");
  const [text, setText] = useState(latest);
  const [busy, setBusy] = useState(false);
  useEffect(() => setText(latest), [latest]);
  if (!canGrade && !gradings.length) return null;
  const grade = async () => {
    if (!agent.account) return;
    setBusy(true);
    try {
      const { attempt: next } = await data.gradeAnswer(
        courseId,
        examId,
        attempt.id,
        {
          question: question.id,
          answer: text,
          account: agent.account.id,
          model: agent.model?.id,
          effort: agent.effort || undefined,
        },
      );
      onGraded(next);
    } catch (reason) {
      toast.error(t.gradeFailed, { description: errorMessage(reason) });
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="grid gap-2">
      {gradings.length > 0 && (
        <p className="text-[0.78125rem] font-medium text-muted-foreground">
          {t.gradings}
        </p>
      )}
      {gradings.map((grading, i) => (
        <GradingView key={grading.id} grading={grading} n={i + 1} />
      ))}
      {canGrade && (
        <>
          {gradings.length > 0 && (
            <label className="grid gap-1.5 text-[0.78125rem] font-medium">
              {t.rewrite}
              <textarea
                value={text}
                onChange={(event) => setText(event.target.value)}
                rows={6}
                className="w-full rounded-[8px] border border-border bg-background px-3 py-2.5 text-[0.875rem] font-normal leading-relaxed outline-none focus-visible:border-foreground/40"
              />
            </label>
          )}
          <div className="flex flex-wrap items-center gap-2">
            <ModelMenu
              accounts={agent.accounts ?? []}
              account={agent.account}
              model={agent.model}
              effort={agent.effort}
              onChoose={agent.choose}
              onManage={() => setConnecting(true)}
              disabled={busy}
            />
            <Button
              size="sm"
              className="ml-auto"
              disabled={busy || !text.trim() || !agent.accounts}
              onClick={() =>
                agent.account ? void grade() : setConnecting(true)
              }
            >
              {busy && <LoaderCircle className="animate-spin" />}
              {busy ? t.grading : gradings.length ? t.regrade : t.agentGrade}
            </Button>
          </div>
          <ConnectDialog
            open={connecting}
            onOpenChange={setConnecting}
            accounts={agent.accounts ?? []}
            error={agent.accountError}
            onRefresh={agent.loadAccounts}
          />
        </>
      )}
    </div>
  );
}
