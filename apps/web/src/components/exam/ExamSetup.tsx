import {
  CircleAlert,
  FileText,
  FileUp,
  LoaderCircle,
  Sparkles,
  Trash2,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { ConnectDialog } from "@/components/agent/ConnectDialog";
import { ModelMenu } from "@/components/agent/ModelMenu";
import { useAgentChoice } from "@/components/agent/use-chat";
import { Button } from "@/components/ui/button";
import { data } from "@/lib/data";
import type { ExamDetail, ExamOptions, QuestionType } from "@/lib/exam-types";
import { useT } from "@/lib/i18n";
import type { CourseDetail, JobRequest } from "@/lib/types";
import { toastDeleted } from "@/lib/undo";
import { useStored } from "@/lib/use-stored";
import { cn, errorMessage } from "@/lib/utils";

const TYPES: QuestionType[] = ["choice", "fill", "short", "essay", "calc"];
const ACCEPT = ".png,.jpg,.jpeg,.webp,.txt,.md";

function Panel({
  title,
  hint,
  children,
}: {
  title: string;
  hint?: string;
  children: React.ReactNode;
}) {
  return (
    <section className="rounded-[10px] border border-border bg-card p-4 shadow-edge sm:p-5">
      <h2 className="text-[0.9375rem] font-semibold">{title}</h2>
      {hint && (
        <p className="mt-1 text-[0.78125rem] text-muted-foreground">{hint}</p>
      )}
      <div className="mt-3.5">{children}</div>
    </section>
  );
}

/** Scope, past papers, question settings and the generation job (local mode only). */
export function ExamSetup({
  courseId,
  course,
  detail,
  onChange,
  onRefresh,
  onStart,
  running,
}: {
  courseId: string;
  course: CourseDetail;
  detail: ExamDetail;
  onChange: (detail: ExamDetail) => void;
  onRefresh: () => Promise<void>;
  onStart: (request: JobRequest) => Promise<unknown>;
  running: boolean;
}) {
  const { t } = useT();
  const examId = detail.exam.id;
  const hidden = new Set(course.info.hiddenDecks ?? []);
  const decks = course.decks.filter(
    (deck) => !deck.hidden && !hidden.has(deck.id),
  );
  // On disk an empty scope means the whole course; here every deck is then shown ticked.
  const [picked, setPicked] = useState<string[]>(() => {
    const ids = decks.map((deck) => deck.id);
    const saved = detail.exam.scope.decks;
    return saved.length ? ids.filter((id) => saved.includes(id)) : ids;
  });
  const scope = picked.length === decks.length ? [] : picked;
  const valid = picked.length > 0 || !decks.length;
  const [options, setOptions] = useState<ExamOptions>(
    detail.exam.options ?? {},
  );
  const [saving, setSaving] = useState(false);
  const [uploading, setUploading] = useState(false);
  const [text, setText] = useStored(
    `marginalia:paste:${courseId}:${examId}`,
    "",
    (value) => typeof value === "string",
  );
  const [over, setOver] = useState(false);
  const [failed, setFailed] = useState(false);
  const [connecting, setConnecting] = useState(false);
  const picker = useRef<HTMLInputElement>(null);
  const agent = useAgentChoice(data);

  const settings = JSON.stringify({ scope, options });
  const saved = JSON.stringify({
    scope: detail.exam.scope.decks,
    options: detail.exam.options ?? {},
  });
  const dirty = valid && settings !== saved;
  const latest = useRef(detail);
  latest.current = detail;
  const save = async () => {
    setSaving(true);
    setFailed(false);
    try {
      const known = new Set(course.videos.map((video) => video.id));
      const exam = await data.updateExam(courseId, examId, {
        scope: {
          decks: scope,
          videos: (detail.exam.scope.videos ?? []).filter((id) =>
            known.has(id),
          ),
        },
        options,
      });
      onChange({
        ...latest.current,
        exam: { ...exam, scope: { ...exam.scope, decks: scope }, options },
      });
    } catch (error) {
      setFailed(true);
      throw error;
    } finally {
      setSaving(false);
    }
  };
  const flush = useRef<(() => void) | null>(null);
  flush.current = dirty ? () => void save().catch(() => {}) : null;
  // Settings save themselves: shortly after the last change, and at once when leaving the tab.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `settings` is what changes
  useEffect(() => {
    if (!dirty) return;
    const timer = setTimeout(() => flush.current?.(), 700);
    return () => clearTimeout(timer);
  }, [settings, dirty]);
  useEffect(() => () => flush.current?.(), []);
  const upload = async (files: File[]) => {
    if (!files.length || uploading) return;
    setUploading(true);
    try {
      const uploads = await data.uploadExamFiles(courseId, examId, files);
      onChange({ ...latest.current, uploads });
    } catch (error) {
      toast.error(t.uploadFailed, { description: errorMessage(error) });
    } finally {
      setUploading(false);
    }
  };
  const addText = async () => {
    if (!text.trim()) return;
    setUploading(true);
    try {
      await data.uploadExamText(courseId, examId, text);
      setText("");
      await onRefresh();
    } catch (error) {
      toast.error(t.uploadFailed, { description: errorMessage(error) });
    } finally {
      setUploading(false);
    }
  };
  const start = async (parts: ("handout" | "quiz")[]) => {
    try {
      if (dirty) await save();
      await onStart({
        kind: "exam",
        options: {
          exam: examId,
          parts,
          account: agent.account?.id ?? "claude",
          model: agent.model?.id,
          effort: agent.effort || undefined,
        },
      });
      window.scrollTo({ top: 0, behavior: "smooth" });
    } catch (error) {
      toast.error(t.startFailed, { description: errorMessage(error) });
    }
  };
  const types = options.types ?? TYPES;
  const all = picked.length === decks.length;
  const loggedOut = agent.accounts !== null && !agent.account;
  const blocked = running || !valid || loggedOut;

  return (
    <div className="mx-auto grid w-full max-w-4xl gap-5 px-4 py-6 sm:px-6 sm:py-8">
      <Panel title={t.scope}>
        <label className="mb-1.5 flex items-center gap-2.5 px-3.5 text-[0.75rem] text-muted-foreground">
          <input
            type="checkbox"
            className="size-3.5 accent-[var(--brand)]"
            checked={all}
            ref={(box) => {
              if (box) box.indeterminate = !all && picked.length > 0;
            }}
            onChange={() => setPicked(all ? [] : decks.map((d) => d.id))}
          />
          {t.selectAll(picked.length, decks.length)}
        </label>
        <fieldset className="grid max-h-72 gap-0.5 overflow-y-auto rounded-[8px] border border-border p-1 sm:grid-cols-2">
          <legend className="sr-only">{t.scope}</legend>
          {decks.map((deck) => (
            <label
              key={deck.id}
              className="flex cursor-pointer items-center gap-2.5 rounded-[6px] px-2.5 py-2 text-[0.8125rem] hover:bg-muted"
            >
              <input
                type="checkbox"
                className="size-3.5 accent-[var(--brand)]"
                checked={picked.includes(deck.id)}
                onChange={(event) =>
                  setPicked((old) =>
                    event.target.checked
                      ? decks
                          .map((d) => d.id)
                          .filter((id) => id === deck.id || old.includes(id))
                      : old.filter((id) => id !== deck.id),
                  )
                }
              />
              <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">
                {deck.title}
              </span>
              <span className="text-[0.75rem] text-muted-foreground">
                {t.pages(deck.slideCount)}
              </span>
            </label>
          ))}
        </fieldset>
        {!valid && (
          <p role="alert" className="mt-2 text-[0.8125rem] text-destructive">
            {t.scopeEmpty}
          </p>
        )}
      </Panel>

      <Panel title={t.pastPapers} hint={t.pastPapersHint}>
        <div
          onDragOver={(event) => {
            event.preventDefault();
            setOver(true);
          }}
          onDragLeave={() => setOver(false)}
          onDrop={(event) => {
            event.preventDefault();
            setOver(false);
            void upload(Array.from(event.dataTransfer.files));
          }}
          className={cn(
            "flex flex-wrap items-center gap-3 rounded-[8px] border border-dashed px-4 py-4 transition-colors",
            over ? "border-brand bg-brand-soft" : "border-foreground/25",
          )}
        >
          <FileUp className="size-5 text-muted-foreground" aria-hidden />
          <Button
            variant="outline"
            size="sm"
            disabled={uploading}
            onClick={() => picker.current?.click()}
          >
            {uploading ? <LoaderCircle className="animate-spin" /> : null}
            {t.chooseFiles}
          </Button>
          <input
            ref={picker}
            type="file"
            multiple
            hidden
            tabIndex={-1}
            accept={ACCEPT}
            onChange={(event) => {
              const files = Array.from(event.target.files ?? []);
              event.target.value = "";
              void upload(files);
            }}
          />
        </div>
        <label className="mt-3 grid gap-1.5 text-[0.78125rem] font-medium">
          {t.pasteText}
          <textarea
            value={text}
            onChange={(event) => setText(event.target.value)}
            placeholder={t.pastePlaceholder}
            rows={4}
            className="rounded-[6px] border border-border bg-background px-3 py-2 text-[0.84375rem] font-normal outline-none focus-visible:border-foreground/40"
          />
        </label>
        <div className="mt-2 flex justify-end">
          <Button
            size="sm"
            variant="outline"
            disabled={!text.trim() || uploading}
            onClick={() => void addText()}
          >
            {t.addText}
          </Button>
        </div>
        {detail.uploads.length > 0 && (
          <ul className="mt-3 grid grid-cols-2 gap-2 sm:grid-cols-4">
            {detail.uploads.map((upload) => (
              <li
                key={upload.name}
                className="group relative overflow-hidden rounded-[8px] border border-border bg-muted"
              >
                <a
                  href={upload.url}
                  aria-label={upload.name}
                  target="_blank"
                  rel="noreferrer"
                  className="block aspect-[4/3]"
                >
                  {upload.kind === "image" ? (
                    <img
                      src={upload.url}
                      alt=""
                      loading="lazy"
                      className="size-full object-contain"
                    />
                  ) : (
                    <span className="grid size-full place-items-center text-muted-foreground">
                      <FileText className="size-6" aria-hidden />
                    </span>
                  )}
                </a>
                <div className="flex items-center gap-1 border-t border-hairline bg-card px-2 py-1">
                  <span className="min-w-0 flex-1 truncate text-[0.75rem]">
                    {upload.name}
                  </span>
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    aria-label={`${t.remove} ${upload.name}`}
                    onClick={async () => {
                      try {
                        const { uploads, trash } = await data.deleteExamUpload(
                          courseId,
                          examId,
                          upload.name,
                        );
                        onChange({ ...latest.current, uploads });
                        toastDeleted(
                          upload.name,
                          trash,
                          () => void onRefresh(),
                        );
                      } catch (error) {
                        toast.error(t.removeFailed, {
                          description: errorMessage(error),
                        });
                      }
                    }}
                  >
                    <Trash2 />
                  </Button>
                </div>
              </li>
            ))}
          </ul>
        )}
      </Panel>

      <Panel title={t.options}>
        <div className="flex flex-wrap gap-4">
          {(
            [
              ["questionCount", t.questionCount, 100, "15"],
              ["minutes", t.minutes, 600, "60"],
            ] as const
          ).map(([key, label, max, placeholder]) => (
            <label
              key={key}
              className="grid gap-1.5 text-[0.78125rem] font-medium"
            >
              {label}
              <input
                type="number"
                inputMode="numeric"
                min={1}
                max={max}
                value={options[key] ?? ""}
                placeholder={placeholder}
                onChange={(event) =>
                  setOptions({
                    ...options,
                    [key]: event.target.value
                      ? Math.max(
                          1,
                          Math.min(max, Math.round(Number(event.target.value))),
                        )
                      : undefined,
                  })
                }
                className="h-9 w-28 rounded-[6px] border border-border bg-background px-3 text-[0.875rem] font-normal outline-none focus-visible:border-foreground/40"
              />
            </label>
          ))}
        </div>
        <fieldset className="mt-3 flex flex-wrap gap-x-4 gap-y-2">
          <legend className="mb-1.5 text-[0.78125rem] font-medium">
            {t.types}
          </legend>
          {TYPES.map((type) => (
            <label
              key={type}
              className="flex items-center gap-1.5 text-[0.8125rem]"
            >
              <input
                type="checkbox"
                className="size-3.5 accent-[var(--brand)]"
                checked={types.includes(type)}
                onChange={(event) => {
                  const next = event.target.checked
                    ? TYPES.filter((x) => x === type || types.includes(x))
                    : types.filter((x) => x !== type);
                  if (next.length) setOptions({ ...options, types: next });
                }}
              />
              {t.typeNames[type]}
            </label>
          ))}
        </fieldset>
        <p
          role="status"
          className="mt-3 flex min-h-7 items-center gap-2 text-[0.75rem] text-muted-foreground"
        >
          {failed ? (
            <>
              <span className="text-destructive">{t.saveFailed}</span>
              <Button
                variant="outline"
                size="xs"
                onClick={() => void save().catch(() => {})}
              >
                {t.tryAgain}
              </Button>
            </>
          ) : saving || dirty ? (
            t.saving
          ) : (
            t.saved
          )}
        </p>
      </Panel>

      <Panel title={t.generate} hint={t.generateHint}>
        {loggedOut && (
          <div className="mb-3 flex flex-wrap items-center gap-x-3 gap-y-2 rounded-[8px] bg-warning/10 px-3 py-2.5 text-[0.8125rem]">
            <CircleAlert className="size-4 shrink-0 text-warning" aria-hidden />
            <span className="min-w-0 flex-1 basis-40">{t.noAccount}</span>
            <Button
              variant="outline"
              size="sm"
              onClick={() => setConnecting(true)}
            >
              {t.connect}
            </Button>
          </div>
        )}
        <div className="flex flex-wrap items-center gap-2">
          <ModelMenu
            accounts={agent.accounts ?? []}
            account={agent.account}
            model={agent.model}
            effort={agent.effort}
            onChoose={agent.choose}
            onManage={() => setConnecting(true)}
            disabled={running}
          />
          <span className="flex-1" />
          <Button
            variant="ghost"
            size="sm"
            disabled={blocked}
            onClick={() => void start(["handout"])}
          >
            {t.generateHandout}
          </Button>
          <Button
            variant="ghost"
            size="sm"
            disabled={blocked}
            onClick={() => void start(["quiz"])}
          >
            {t.generateQuiz}
          </Button>
          <Button
            disabled={blocked}
            onClick={() => void start(["handout", "quiz"])}
          >
            <Sparkles /> {t.generate}
          </Button>
        </div>
      </Panel>
      <ConnectDialog
        open={connecting}
        onOpenChange={setConnecting}
        accounts={agent.accounts ?? []}
        error={agent.accountError}
        onRefresh={agent.loadAccounts}
      />
    </div>
  );
}
