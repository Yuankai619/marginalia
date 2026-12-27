import { BookOpen, Check, CircleAlert, PenLine, Plus } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { useBlocker, useLocation } from "react-router-dom";
import { toast } from "sonner";
import { Markdown } from "@/components/Markdown";
import {
  bothVersions,
  ConflictDialog,
} from "@/components/notes/ConflictDialog";
import { NoteEditor, type SlidePick } from "@/components/notes/NoteEditor";
import { Button, ButtonLink } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm";
import { EmptyState, LoadingState, RetryButton } from "@/components/ui/states";
import { ConflictError, type Saved } from "@/lib/adapter";
import { type ImageSource, UPLOAD_PLACEHOLDER } from "@/lib/assets";
import { data } from "@/lib/data";
import type { ExamDetail, Section, SectionMeta } from "@/lib/exam-types";
import { useT } from "@/lib/i18n";
import {
  adoptDraft,
  keepDraft,
  keptDraft,
  places,
  rememberPlace,
} from "@/lib/keep";
import type { CourseDetail } from "@/lib/types";
import { cn, errorMessage } from "@/lib/utils";

/** An open section; `version` is the text it was opened on, and the server refuses to replace anything newer. */
type Draft = {
  section: number;
  markdown: string;
  saved: string;
  version: string | null;
};

/** The cram handout: a table of contents beside every section in reading order, each editable like a note. */
export function Handout({
  courseId,
  course,
  detail,
  source,
  version,
  setupPath,
}: {
  courseId: string;
  course: CourseDetail;
  detail: ExamDetail;
  source: ImageSource;
  /** Changes when a job may have rewritten the handout. */
  version: number;
  setupPath: string;
}) {
  const { t } = useT();
  const { hash } = useLocation();
  const examId = detail.exam.id;
  const [sections, setSections] = useState<Section[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [saving, setSaving] = useState(false);
  const [active, setActive] = useState<number | null>(null);
  const [slides, setSlides] = useState<SlidePick[]>([]);
  const [conflict, setConflict] = useState<Saved | null>();
  const [unkept, setUnkept] = useState(false); // the browser would not store the draft
  const draftRef = useRef(draft); // what is typed right now, for replies that come back later
  draftRef.current = draft;
  const main = useRef<HTMLDivElement>(null);

  /** What to do once the reader agrees to drop the open draft. */
  const [discarding, setDiscarding] = useState<(() => void) | null>(null);
  const load = useCallback(() => {
    setError(null);
    data
      .handout(courseId, examId)
      .then(setSections, (reason) => setError(errorMessage(reason)));
  }, [courseId, examId]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: version asks for a fresh handout
  useEffect(load, [load, version]);

  // Once, when the handout first appears: go back to the section being read, and to an edit a reload cut off.
  const placed = useRef(false);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  useEffect(() => {
    if (!sections || placed.current) return;
    placed.current = true;
    const place = `exam:${examId}`;
    const wanted =
      Number(/^#section-(\d+)$/.exec(hash)?.[1]) ||
      places(courseId)[place] ||
      0;
    if (hash || wanted !== sections[0]?.section)
      document.getElementById(`section-${wanted}`)?.scrollIntoView();
    if (!data.editable) return;
    const next = (sections.at(-1)?.section ?? 0) + 1;
    (async () => {
      for (const n of [...sections.map((s) => s.section), next]) {
        const parts = [courseId, place, n];
        const kept = keptDraft(parts) ?? (await adoptDraft(parts));
        // Someone who already opened a section keeps it; this one waits for the next visit.
        if (!alive.current || draftRef.current) return;
        if (!kept) continue;
        const section = sections.find((s) => s.section === n);
        const saved = section?.markdown ?? "";
        if (kept.markdown === saved) {
          keepDraft(parts, null);
          continue;
        }
        setDraft({
          section: n,
          markdown: kept.markdown,
          saved,
          version: kept.version,
        });
        toast(t.restored, {
          description:
            kept.version === (section?.version ?? null)
              ? undefined
              : t.draftChanged,
        });
        return;
      }
    })();
  }, [sections, courseId, examId, hash, t]);

  // Slide thumbnails for the editor's「插入投影片截圖」, loaded the first time someone edits.
  const editing = draft !== null;
  // biome-ignore lint/correctness/useExhaustiveDependencies: load once per exam when editing starts
  useEffect(() => {
    if (!editing || slides.length) return;
    const ids = detail.exam.scope.decks.length
      ? detail.exam.scope.decks
      : course.decks.map((deck) => deck.id);
    Promise.all(ids.map((id) => data.deck(courseId, id).catch(() => null)))
      .then((decks) =>
        setSlides(
          decks.flatMap((value) =>
            value
              ? value.slides.map((slide) => ({
                  deck: value.deck.id,
                  deckTitle: value.deck.title,
                  index: slide.index,
                  title: slide.title,
                  thumb: slide.thumb,
                }))
              : [],
          ),
        ),
      )
      .catch(() => {});
  }, [editing]);

  // Highlight the section being read in the table of contents.
  useEffect(() => {
    if (!sections?.length) return;
    const observer = new IntersectionObserver(
      (entries) => {
        const visible = entries
          .filter((entry) => entry.isIntersecting)
          .sort((a, b) => a.boundingClientRect.top - b.boundingClientRect.top);
        if (!visible[0]) return;
        const section = Number(
          (visible[0].target as HTMLElement).dataset.section,
        );
        setActive(section);
        rememberPlace(courseId, `exam:${examId}`, section);
      },
      { rootMargin: "-100px 0px -60% 0px" },
    );
    for (const node of main.current?.querySelectorAll("[data-section]") ?? [])
      observer.observe(node);
    return () => observer.disconnect();
  }, [sections, courseId, examId]);

  const dirty = draft !== null && draft.markdown !== draft.saved;
  // Switching tabs or leaving the exam is an in-app navigation, which beforeunload does not see.
  const blocker = useBlocker(dirty || saving);
  const keep = (value: Draft | null) => {
    const now = value ?? draft;
    if (now)
      setUnkept(
        !keepDraft(
          [courseId, `exam:${examId}`, now.section],
          value && value.markdown !== value.saved
            ? {
                markdown: value.markdown,
                base: value.saved,
                version: value.version,
              }
            : null,
        ),
      );
    draftRef.current = value;
    setDraft(value);
  };
  useEffect(() => {
    if (!dirty) return;
    const unload = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener("beforeunload", unload);
    return () => window.removeEventListener("beforeunload", unload);
  }, [dirty]);

  const save = async (close: boolean) => {
    if (!draft || saving) return;
    if (UPLOAD_PLACEHOLDER.test(draft.markdown)) {
      toast.error(t.saveFailed, { description: t.uploadPending });
      return;
    }
    setSaving(true);
    const { section, markdown } = draft;
    try {
      const result = await data.saveSection(
        courseId,
        examId,
        section,
        markdown,
        draft.version,
      );
      showSaved(section, { ...result, markdown });
      const now = draftRef.current;
      if (now?.section !== section) return;
      // Keep whatever was typed while the request was on its way.
      keep(
        close && now.markdown === markdown
          ? null
          : { ...now, saved: markdown, version: result.version },
      );
    } catch (reason) {
      if (reason instanceof ConflictError) setConflict(reason.current);
      else toast.error(t.saveFailed, { description: errorMessage(reason) });
    } finally {
      setSaving(false);
    }
  };
  /** Takes over what is saved now; null when the section is gone. */
  const showSaved = (
    section: number,
    saved: (Omit<Saved, "meta"> & { meta: SectionMeta }) | null,
  ) =>
    setSections((old) => {
      const next = (old ?? []).filter((s) => s.section !== section);
      if (saved)
        next.push({
          ...saved.meta,
          section,
          title:
            old?.find((s) => s.section === section)?.title ?? saved.meta.title,
          markdown: saved.markdown,
          version: saved.version,
        });
      return next.sort((a, b) => a.section - b.section);
    });
  const resolveConflict = (choice: "mine" | "theirs" | "both") => {
    if (!draft || conflict === undefined) return;
    const mine = draft.markdown;
    const base: Draft = {
      section: draft.section,
      markdown: conflict?.markdown ?? "",
      saved: conflict?.markdown ?? "",
      version: conflict?.version ?? null,
    };
    setConflict(undefined);
    showSaved(
      draft.section,
      conflict && {
        ...conflict,
        meta: conflict.meta as unknown as SectionMeta,
      },
    );
    if (choice === "theirs") {
      keep(null);
      toast(t.conflict.replaced, {
        duration: 10_000,
        action: {
          label: t.conflict.undo,
          onClick: () => draftRef.current ?? keep({ ...base, markdown: mine }),
        },
      });
    } else
      keep({
        ...base,
        markdown:
          choice === "mine"
            ? mine
            : bothVersions(mine, base.markdown, t.conflict.otherVersion),
      });
    if (choice === "mine") setSaveNow(true);
  };
  // 「用我的」 saves on top of the version just shown, once that is the draft's own.
  const [saveNow, setSaveNow] = useState(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `save` is this render's
  useEffect(() => {
    if (!saveNow) return;
    setSaveNow(false);
    void save(false);
  }, [saveNow]);
  const open = (section: number, markdown: string, version: string | null) => {
    const start = () => {
      if (draft) keepDraft([courseId, `exam:${examId}`, draft.section], null);
      setUnkept(false);
      setDraft({ section, markdown, saved: markdown, version });
    };
    if (dirty) setDiscarding(() => start);
    else start();
  };
  const cancel = () =>
    dirty ? setDiscarding(() => () => keep(null)) : keep(null);

  const editor = draft && (
    <SectionEditor
      draft={draft}
      saving={saving}
      source={source}
      slides={slides}
      unkept={unkept}
      onChange={(markdown) => {
        // The editor also reports once more while it closes; that must not open the draft again.
        if (draftRef.current?.section === draft.section)
          keep({ ...draftRef.current, markdown });
      }}
      dirty={dirty}
      onSave={() => void save(false)}
      onDone={() => void save(true)}
      onCancel={cancel}
      upload={(file, signal) =>
        data.uploadExamAsset(courseId, examId, file, signal)
      }
    />
  );

  if (error && !sections)
    return (
      <EmptyState
        tone="error"
        icon={CircleAlert}
        title={t.handoutFailed}
        description={error}
        action={<RetryButton label={t.tryAgain} onClick={load} />}
      />
    );
  if (!sections) return <LoadingState label={t.loading} />;
  if (!sections.length && !data.editable)
    return <EmptyState icon={BookOpen} title={t.noHandout} className="py-16" />;

  return (
    <div className="mx-auto flex w-full max-w-6xl gap-8 px-4 py-6 sm:px-6 sm:py-8">
      <nav
        aria-label={t.contents}
        className="sticky top-28 hidden max-h-[calc(100dvh-8rem)] w-56 shrink-0 self-start overflow-y-auto lg:block"
      >
        <p className="mb-2 text-[0.75rem] font-medium text-muted-foreground">
          {t.contents}
        </p>
        <ol className="grid gap-0.5 text-[0.8125rem]">
          {sections.map((section) => (
            <li key={section.section}>
              <a
                href={`#section-${section.section}`}
                className={cn(
                  "block rounded-[5px] px-2 py-1.5 leading-snug hover:bg-muted",
                  active === section.section
                    ? "bg-muted font-medium text-foreground"
                    : "text-muted-foreground",
                )}
              >
                <span className="nums mr-1.5 text-muted-foreground">
                  {section.section}.
                </span>
                {section.title}
              </a>
            </li>
          ))}
        </ol>
      </nav>
      <div ref={main} className="min-w-0 flex-1">
        <details className="mb-5 rounded-[8px] border border-border bg-card lg:hidden">
          <summary className="cursor-pointer px-3 py-2.5 text-[0.8125rem] font-medium">
            {t.contents}
          </summary>
          <ol className="grid gap-0.5 border-t border-hairline p-2 text-[0.8125rem]">
            {sections.map((section) => (
              <li key={section.section}>
                <a
                  href={`#section-${section.section}`}
                  className="block rounded-[5px] px-2 py-1.5 hover:bg-muted"
                >
                  {section.section}. {section.title}
                </a>
              </li>
            ))}
          </ol>
        </details>
        {!sections.length && (
          <EmptyState
            icon={BookOpen}
            title={t.noHandout}
            action={<ButtonLink to={setupPath}>{t.goSetup}</ButtonLink>}
            className="rounded-[10px] border border-dashed border-border py-12"
          />
        )}
        {sections.map((section) => (
          <section
            key={section.section}
            id={`section-${section.section}`}
            data-section={section.section}
            className="scroll-mt-28 border-b border-hairline pb-8 pt-2 last:border-b-0"
          >
            <header className="mb-3 flex items-start gap-3">
              <h2 className="min-w-0 flex-1 text-[1.3125rem] font-semibold leading-snug tracking-tight">
                <span className="nums mr-2 text-muted-foreground">
                  {section.section}.
                </span>
                {section.title}
              </h2>
              {data.editable && draft?.section !== section.section && (
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={() =>
                    open(
                      section.section,
                      section.markdown,
                      section.version ?? null,
                    )
                  }
                >
                  <PenLine /> {t.edit}
                </Button>
              )}
            </header>
            {draft?.section === section.section ? (
              editor
            ) : (
              <Markdown markdown={section.markdown} source={source} />
            )}
          </section>
        ))}
        {data.editable &&
          (draft && !sections.some((s) => s.section === draft.section) ? (
            <section className="pt-4">{editor}</section>
          ) : (
            <div className="pt-4">
              <Button
                variant="outline"
                size="sm"
                onClick={() =>
                  open(
                    (sections.at(-1)?.section ?? 0) + 1,
                    `## ${t.newSection}\n\n`,
                    null,
                  )
                }
              >
                <Plus /> {t.addSection}
              </Button>
            </div>
          ))}
      </div>
      <ConflictDialog
        mine={draft?.markdown ?? ""}
        theirs={conflict}
        busy={saving}
        labels={t.conflict}
        onMine={() => resolveConflict("mine")}
        onTheirs={() => resolveConflict("theirs")}
        onBoth={() => resolveConflict("both")}
        onClose={() => setConflict(undefined)}
      />
      <ConfirmDialog
        open={blocker.state === "blocked" || discarding !== null}
        onClose={() => {
          if (blocker.state === "blocked") blocker.reset();
          setDiscarding(null);
        }}
        onDone={() => setDiscarding(null)}
        title={t.unsavedTitle}
        confirm={t.discard}
        cancel={t.keepEditing}
        danger
        onConfirm={() => {
          if (blocker.state === "blocked") {
            keep(null);
            blocker.proceed();
          } else discarding?.();
        }}
      />
    </div>
  );
}

function SectionEditor({
  draft,
  saving,
  source,
  slides,
  dirty,
  unkept,
  onChange,
  onSave,
  onDone,
  onCancel,
  upload,
}: {
  draft: Draft;
  saving: boolean;
  source: ImageSource;
  slides: SlidePick[];
  dirty: boolean;
  unkept: boolean;
  onChange: (markdown: string) => void;
  onSave: () => void;
  onDone: () => void;
  onCancel: () => void;
  upload: (file: File, signal: AbortSignal) => Promise<string>;
}) {
  const { t } = useT();
  return (
    <div className="overflow-hidden rounded-[10px] border border-border bg-card shadow-edge">
      <div className="flex h-[min(42rem,75dvh)] flex-col">
        <NoteEditor
          value={draft.markdown}
          onChange={onChange}
          onSave={onSave}
          source={source}
          uploadImage={upload}
          slides={slides}
          slideLabels={{ insert: t.insertSlide, filter: t.filterSlides }}
          placeholderText="Markdown"
        />
      </div>
      <div className="flex items-center justify-end gap-2 border-t border-hairline px-3 py-2">
        <span
          role="status"
          className={cn(
            "mr-auto text-[0.75rem]",
            unkept && dirty ? "text-destructive" : "text-muted-foreground",
          )}
        >
          {saving
            ? t.saving
            : dirty
              ? unkept
                ? t.notBackedUp
                : t.unsaved
              : ""}
        </span>
        <Button variant="ghost" size="sm" onClick={onCancel}>
          {t.cancel}
        </Button>
        <Button size="sm" disabled={saving} onClick={onDone}>
          <Check /> {t.done}
        </Button>
      </div>
    </div>
  );
}
