import { BookOpen, Check, CircleAlert, PenLine, Plus } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import { toast } from "sonner";
import { Markdown } from "@/components/Markdown";
import { ConflictDialog } from "@/components/notes/ConflictDialog";
import { NoteEditor, type SlidePick } from "@/components/notes/NoteEditor";
import { Button, ButtonLink } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm";
import { EmptyState, LoadingState, RetryButton } from "@/components/ui/states";
import { HttpError, type Saved } from "@/lib/adapter";
import type { ImageSource } from "@/lib/assets";
import { data } from "@/lib/data";
import { draftsUnder, Moved, type Originals, type Target } from "@/lib/drafts";
import type { ExamDetail, Section, SectionMeta } from "@/lib/exam-types";
import { useT } from "@/lib/i18n";
import { places, rememberPlace } from "@/lib/keep";
import type { CourseDetail } from "@/lib/types";
import { answered, useDrafts } from "@/lib/use-drafts";
import { cn, errorMessage } from "@/lib/utils";

/** A section as it is saved now. */
type SavedSection = Omit<Saved, "meta"> & { meta: SectionMeta };

const sectionOf = (target: Target<SavedSection>) => Number(target.parts[2]);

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
  const { hash, pathname } = useLocation();
  const navigate = useNavigate();
  const examId = detail.exam.id;
  const examKey = detail.exam.uid ?? `${courseId}:${examId}`;
  const [sections, setSections] = useState<Section[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0); // bumped to look for unsaved text again
  const {
    session,
    open: draft,
    dirty,
    saving,
    unkept,
    conflict,
    blocker,
    start,
    reopen,
    save,
    resolve,
  } = useDrafts<SavedSection>(t, () => {
    navigate(pathname);
    setAttempt((old) => old + 1);
  });
  const editingSection = draft && sectionOf(draft.target);
  /** The number a new section gets. */
  const next = (sections?.at(-1)?.section ?? 0) + 1;
  const [active, setActive] = useState<number | null>(null);
  const [slides, setSlides] = useState<SlidePick[]>([]);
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

  /** One section, for the editor. */
  const target = (section: number): Target<SavedSection> => ({
    parts: ["handout", examKey, section],
    write: async (markdown, base, requireOpen) => {
      try {
        const outcome = await answered(
          data
            .saveSection(courseId, examId, section, markdown, base)
            .then((saved) => ({ ...saved, markdown })),
        );
        if ("conflict" in outcome && !outcome.conflict && base !== null)
          await moveToEnd(section, requireOpen);
        return outcome;
      } catch (reason) {
        if (reason instanceof HttpError && reason.status === 404)
          await moveToEnd(section, requireOpen);
        throw reason;
      }
    },
    show: (saved) => showSaved(section, saved),
  });
  const append = (number: number) => {
    const moved = session.move(target(number));
    if (moved) toast(t.sectionMoved, { description: t.sectionMovedHint });
    return moved;
  };
  /** After a save was refused: when the handout got shorter and `section` is gone, its text becomes a new last one. */
  const moveToEnd = async (section: number, requireOpen: () => void) => {
    requireOpen();
    const now = await data.handout(courseId, examId).catch(() => null);
    requireOpen();
    if (!now || now.some((s) => s.section === section)) return;
    setSections(now);
    if (append((now.at(-1)?.section ?? 0) + 1)) throw new Moved();
  };
  // Once, when the handout first appears: go back to the section being read.
  const placed = useRef(false);
  useEffect(() => {
    if (!sections || placed.current) return;
    placed.current = true;
    const wanted =
      Number(/^#section-(\d+)$/.exec(hash)?.[1]) ||
      places(courseId)[`exam:${examId}`] ||
      0;
    if (hash || wanted !== sections[0]?.section)
      document.getElementById(`section-${wanted}`)?.scrollIntoView();
  }, [sections, courseId, examId, hash]);
  // And to unsaved text, the first section that has any.
  const ready = sections !== null;
  // biome-ignore lint/correctness/useExhaustiveDependencies: once per visit; `attempt` asks again
  useEffect(() => {
    if (!sections || !data.editable) return;
    let active = true;
    (async () => {
      // Text for sections past the end is from a longer handout.
      const past = draftsUnder(["handout", examKey])
        .map(Number)
        .filter((n) => n > next)
        .sort((a, b) => a - b);
      for (const n of new Set([
        ...sections.map((s) => s.section),
        next,
        ...past,
      ])) {
        const saved = sections.find((s) => s.section === n);
        const text = {
          markdown: saved?.markdown ?? "",
          version: saved?.version ?? null,
        };
        // Written on a section that is gone by now, or a new one.
        const back = () => {
          const { open } = session.state;
          // Past the end it has already been moved, and said so.
          if (!open || sectionOf(open.target) !== n) return;
          if (open.version === null || !append(next)) toast(t.restored);
        };
        if (
          await (n < next
            ? reopen(target(n), text, () => active)
            : reopen(target(n), text, () => active, back, true))
        )
          return;
        // Someone who already opened a section keeps it; this one waits for the next visit.
        if (!active || session.state.open) return;
      }
    })();
    return () => {
      active = false;
    };
  }, [ready, examKey, attempt]);
  // Unsaved text of a section that is no longer there becomes a new one at the end.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `target` is new each time
  useEffect(() => {
    if (!sections || !editingSection || editingSection <= next || saving)
      return;
    if (!append(next) && !session.state.dirty) session.discard();
  }, [sections, editingSection, saving]);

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

  /** Takes over what is saved now; null when the section is gone. */
  const showSaved = (section: number, saved: SavedSection | null) =>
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
  const open = (section: number, markdown: string, version: string | null) => {
    const begin = () => start(target(section), { markdown, version });
    if (dirty) setDiscarding(() => begin);
    else begin();
  };
  const cancel = () =>
    dirty ? setDiscarding(() => () => session.discard()) : session.discard();
  const done = async () => {
    // Whatever was typed while it was being saved keeps the editor open.
    if ((await save()) && !session.state.dirty) session.discard();
  };

  const editor = draft && (
    <SectionEditor
      markdown={draft.markdown}
      originals={session.originals}
      saving={saving}
      source={source}
      slides={slides}
      unkept={unkept}
      onChange={session.change}
      dirty={dirty}
      onSave={() => void save()}
      onDone={() => void done()}
      onCancel={cancel}
      upload={(file, signal) =>
        session.track(data.uploadExamAsset(courseId, examId, file, signal))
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
              {data.editable && editingSection !== section.section && (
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
            {editingSection === section.section ? (
              editor
            ) : (
              <Markdown markdown={section.markdown} source={source} />
            )}
          </section>
        ))}
        {data.editable &&
          (draft && !sections.some((s) => s.section === editingSection) ? (
            <section className="pt-4">{editor}</section>
          ) : (
            <div className="pt-4">
              <Button
                variant="outline"
                size="sm"
                onClick={() => open(next, `## ${t.newSection}\n\n`, null)}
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
        onMine={() => resolve("mine")}
        onTheirs={() => resolve("theirs")}
        onBoth={() => resolve("both")}
        onClose={() => session.postpone()}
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
            session.discard();
            blocker.proceed();
          } else discarding?.();
        }}
      />
    </div>
  );
}

function SectionEditor({
  markdown,
  originals,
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
  markdown: string;
  originals: Originals;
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
          value={markdown}
          originals={originals}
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
