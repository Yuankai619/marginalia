import {
  ArrowRight,
  ChevronDown,
  CircleAlert,
  Download,
  Eye,
  EyeOff,
  Film,
  Mic,
  Pencil,
  Presentation,
  Trash2,
} from "lucide-react";
import { useEffect, useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import { toast } from "sonner";
import { AppShell } from "@/components/AppShell";
import { AlignmentView } from "@/components/course/AlignmentView";
import { DeckCard } from "@/components/course/DeckCard";
import { DownloadSite } from "@/components/course/DownloadSite";
import { ExportDialog } from "@/components/course/ExportDialog";
import { GenerateDialog } from "@/components/course/GenerateDialog";
import { ImportZone } from "@/components/course/ImportZone";
import { JobCard } from "@/components/course/JobCard";
import { RenameDialog } from "@/components/course/RenameDialog";
import { TrashList } from "@/components/course/TrashList";
import { VideoList } from "@/components/course/VideoList";
import { ExamList } from "@/components/exam/ExamList";
import { Button, ButtonLink } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm";
import { type MenuAction, MoreMenu } from "@/components/ui/menu";
import { EmptyState, LoadingState, RetryButton } from "@/components/ui/states";
import { VideoPlayer } from "@/components/VideoPlayer";
import type { MaterialKind } from "@/lib/adapter";
import { data } from "@/lib/data";
import { jobFinished, jobRequest, jobRetryable } from "@/lib/job-view";
import { places } from "@/lib/keep";
import type { Alignment, CourseDetail, Deck, Job, Video } from "@/lib/types";
import { toastDeleted } from "@/lib/undo";
import { useJobs } from "@/lib/use-jobs";
import { useStored } from "@/lib/use-stored";
import { useTitle } from "@/lib/use-title";
import { errorMessage } from "@/lib/utils";
import { videoSource } from "@/lib/video";
import { processAgain } from "@/recordings/api";

type Material = { kind: MaterialKind; id: string; title: string };
const NO_CAPTIONS: never[] = [];

export function CourseHome() {
  const { courseId = "" } = useParams();
  // A fresh page per course: nothing typed or opened for one course can leak into the next.
  return <CoursePage key={courseId} courseId={courseId} />;
}

function CoursePage({ courseId }: { courseId: string }) {
  const navigate = useNavigate();
  const [course, setCourse] = useState<CourseDetail | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [alignment, setAlignment] = useState<Alignment | null>(null);
  const [version, setVersion] = useState(0);
  const [generating, setGenerating] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [settings, setSettings] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [renaming, setRenaming] = useState<Material | null>(null);
  const [deleting, setDeleting] = useState<Material | null>(null);
  const [showHidden, setShowHidden] = useState(false);
  const [playing, setPlaying] = useState<{ video: string; time: number }>();
  const [lastSlides] = useState(() => places(courseId));
  const [dismissed, setDismissed] = useStored<string[]>(
    "marginalia:dismissed-jobs",
    [],
    (value) => Array.isArray(value),
  );

  const refresh = async () => {
    const [next, nextAlignment] = await Promise.all([
      data.course(courseId),
      data.alignment(courseId).catch(() => null),
    ]);
    setCourse(next);
    setAlignment(nextAlignment);
    setVersion((old) => old + 1);
  };
  const reload = () =>
    void refresh().catch((reason) =>
      toast.error("更新畫面失敗", { description: errorMessage(reason) }),
    );
  const load = () => {
    setError(null);
    refresh().catch((reason) => setError(errorMessage(reason)));
  };
  // biome-ignore lint/correctness/useExhaustiveDependencies: load once per course
  useEffect(load, [courseId]);
  const { jobs, finished, start, cancel } = useJobs(courseId, reload);
  const active = jobs.filter((job) => !jobFinished(job));
  const lastEnded = jobs.find(jobFinished);
  const shownJobs = jobs.filter(
    (job) =>
      !jobFinished(job) ||
      (!dismissed.includes(job.id) &&
        (finished.includes(job.id) ||
          (job === lastEnded && job.state === "failed" && !active.length))),
  );
  const running = active.find((job) => job.state === "running");
  useTitle(
    running && `${Math.round(running.progress * 100)}%`,
    course?.info.title,
  );

  const retry = async (job: Job) => {
    if (job.kind === "export") return setExporting(true); // what it would publish has to be confirmed again
    if (job.params?.recording) await processAgain(job.params.recording);
    else await start(jobRequest(job));
    setDismissed((old) => [...old.slice(-50), job.id]);
  };
  const act = async (action: () => Promise<unknown>, failed: string) => {
    try {
      await action();
      await refresh();
    } catch (reason) {
      toast.error(failed, { description: errorMessage(reason) });
    }
  };

  const hidden = new Set(course?.info.hiddenDecks ?? []);
  const decks =
    course?.decks.map((deck) => ({
      ...deck,
      hidden: deck.hidden || hidden.has(deck.id),
    })) ?? [];
  const visible = decks.filter((deck) => !deck.hidden);
  const others = decks.filter((deck) => deck.hidden);
  const materialActions = (item: Material): MenuAction[] => [
    { label: "重新命名", icon: <Pencil />, onSelect: () => setRenaming(item) },
    {
      label: "刪除",
      icon: <Trash2 />,
      danger: true,
      onSelect: () => setDeleting(item),
    },
  ];
  const deckActions = (deck: Deck): MenuAction[] | undefined => {
    if (!data.editable) return undefined;
    const [rename, remove] = materialActions({
      kind: "decks",
      id: deck.id,
      title: deck.title,
    });
    const listed = hidden.has(deck.id);
    // Some decks are set aside by the server (syllabus and the like); only the course's own list can be changed.
    const move: MenuAction[] =
      listed || !deck.hidden
        ? [
            {
              label: listed ? "移回投影片" : "移到其他文件",
              icon: listed ? <Eye /> : <EyeOff />,
              onSelect: () =>
                void act(
                  () =>
                    data.updateCourse(courseId, {
                      hiddenDecks: listed
                        ? [...hidden].filter((id) => id !== deck.id)
                        : [...hidden, deck.id],
                    }),
                  "移動失敗",
                ),
            },
          ]
        : [];
    return [rename, ...move, remove];
  };
  const source = (video: Video) =>
    videoSource(course, courseId, video.id, data.editable);
  const playingVideo = course?.videos.find((v) => v.id === playing?.video);
  const playingSource = playingVideo && source(playingVideo);
  const deckGrid = (items: Deck[]) => (
    <ul className="grid grid-cols-2 gap-3 md:grid-cols-3 xl:grid-cols-4">
      {items.map((deck) => (
        <li key={deck.id}>
          <DeckCard
            courseId={courseId}
            deck={deck}
            lastSlide={lastSlides[deck.id]}
            version={version}
            actions={deckActions(deck)}
          />
        </li>
      ))}
    </ul>
  );
  return (
    <AppShell
      readOnly={!data.editable}
      crumbs={[{ label: course?.info.title ?? "課程" }]}
      actions={
        data.mode === "local" && (
          <ButtonLink
            size="sm"
            variant="outline"
            to={`/record?course=${encodeURIComponent(courseId)}`}
          >
            <Mic /> 錄製
          </ButtonLink>
        )
      }
    >
      {error ? (
        <EmptyState
          tone="error"
          icon={CircleAlert}
          title="無法開啟這門課"
          description={error}
          action={
            <>
              <RetryButton onClick={load} />
              <ButtonLink variant="ghost" to="/">
                回到課程列表
              </ButtonLink>
            </>
          }
        />
      ) : !course ? (
        <LoadingState label="讀取課程" />
      ) : (
        <div className="mx-auto grid w-full max-w-6xl grid-cols-[minmax(0,1fr)] gap-8 px-4 py-8 sm:px-6 sm:py-10">
          <header className="flex flex-wrap items-end justify-between gap-4">
            <div className="min-w-0">
              <h1 className="text-[1.625rem] font-semibold tracking-tight [overflow-wrap:anywhere] sm:text-[1.875rem]">
                {course.info.title}
              </h1>
              <p className="mt-1.5 flex flex-wrap gap-x-4 text-[0.875rem] text-muted-foreground">
                {course.info.subtitle && <span>{course.info.subtitle}</span>}
                <span>{visible.length} 份投影片</span>
                <span>{course.videos.length} 部錄影</span>
              </p>
            </div>
            {data.editable && (
              <div className="flex items-center gap-1.5">
                {visible.length > 0 && (
                  <Button
                    onClick={() => setGenerating(true)}
                    disabled={active.some((job) => job.kind === "pipeline")}
                  >
                    產生筆記
                  </Button>
                )}
                <MoreMenu
                  label="課程的更多動作"
                  actions={[
                    {
                      label: "修改名稱",
                      icon: <Pencil />,
                      onSelect: () => setSettings(true),
                    },
                    {
                      label: "匯出網站",
                      icon: <Download />,
                      disabled: !visible.some((deck) => deck.rendered),
                      onSelect: () => setExporting(true),
                    },
                    {
                      label: "刪除課程",
                      icon: <Trash2 />,
                      danger: true,
                      onSelect: () => setRemoving(true),
                    },
                  ]}
                />
              </div>
            )}
          </header>
          {shownJobs.length > 0 && (
            <div className="grid gap-3">
              {shownJobs.map((job) => (
                <JobCard
                  key={job.id}
                  job={job}
                  onCancel={() => cancel(job.id)}
                  onRetry={
                    jobRetryable(job) ||
                    job.kind === "export" ||
                    job.params?.recording
                      ? () => retry(job)
                      : undefined
                  }
                  onDismiss={() =>
                    setDismissed((old) => [...old.slice(-50), job.id])
                  }
                >
                  <JobResult
                    job={job}
                    courseId={courseId}
                    firstDeck={visible.find((deck) => deck.noteCount)}
                  />
                </JobCard>
              ))}
            </div>
          )}
          {data.editable && (
            <ImportZone
              courseId={courseId}
              course={course}
              onImported={refresh}
            />
          )}
          <section aria-labelledby="decks-title">
            <h2
              id="decks-title"
              className="mb-3 text-[0.9375rem] font-semibold"
            >
              投影片
            </h2>
            {visible.length ? (
              deckGrid(visible)
            ) : (
              <EmptyState
                className="rounded-[10px] border border-dashed border-border py-10"
                icon={Presentation}
                title="還沒有投影片"
                description={
                  data.editable
                    ? "先在上面加入投影片，就能產生筆記。"
                    : undefined
                }
              />
            )}
            {others.length > 0 && (
              <div className="mt-3">
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={() => setShowHidden(!showHidden)}
                  aria-expanded={showHidden}
                >
                  <ChevronDown
                    className={
                      showHidden
                        ? "transition-transform"
                        : "-rotate-90 transition-transform"
                    }
                  />
                  其他文件 {others.length} 份（不產生筆記）
                </Button>
                {showHidden && <div className="mt-3">{deckGrid(others)}</div>}
              </div>
            )}
          </section>
          <ExamList
            courseId={courseId}
            version={version}
            onChange={() => setVersion((old) => old + 1)}
          />
          {(course.videos.length > 0 || data.editable) && (
            <section aria-labelledby="videos-title">
              <h2
                id="videos-title"
                className="mb-3 text-[0.9375rem] font-semibold"
              >
                上課錄影
              </h2>
              {course.videos.length ? (
                <VideoList
                  courseId={courseId}
                  videos={course.videos}
                  playable={(video) => source(video) !== null}
                  onPlay={(video) => setPlaying({ video: video.id, time: 0 })}
                  actions={
                    data.editable
                      ? (video) =>
                          materialActions({
                            kind: "videos",
                            id: video.id,
                            title: video.title,
                          })
                      : undefined
                  }
                />
              ) : (
                <EmptyState
                  className="rounded-[10px] border border-dashed border-border py-10"
                  icon={Film}
                  title="還沒有錄影"
                  description="加入錄影後，筆記會附上老師講到那一頁的時間點。沒有也可以產生筆記。"
                />
              )}
            </section>
          )}
          {alignment && (
            <AlignmentView
              courseId={courseId}
              alignment={alignment}
              decks={decks}
              videos={course.videos}
            />
          )}
          <TrashList
            courseId={courseId}
            version={version}
            onRestored={reload}
          />
        </div>
      )}
      {playing && playingVideo && playingSource && (
        <VideoPlayer
          target={playing}
          src={playingSource}
          title={playingVideo.title}
          captions={NO_CAPTIONS}
          onClose={() => setPlaying(undefined)}
        />
      )}
      {course && data.editable && (
        <>
          <GenerateDialog
            open={generating}
            onOpenChange={setGenerating}
            decks={visible}
            hasVideos={course.videos.length > 0}
            onStart={start}
          />
          <ExportDialog
            open={exporting}
            onClose={() => setExporting(false)}
            course={course}
            onStart={start}
          />
          <RenameDialog
            open={settings}
            onClose={() => setSettings(false)}
            heading="修改課程名稱"
            label="課程名稱"
            value={course.info.title}
            second={{
              label: "副標題（選填）",
              value: course.info.subtitle ?? "",
            }}
            onSave={async (title, subtitle) => {
              await data.updateCourse(courseId, { title, subtitle });
              await refresh();
            }}
          />
          <RenameDialog
            open={renaming !== null}
            onClose={() => setRenaming(null)}
            heading="重新命名"
            label="名稱"
            value={renaming?.title ?? ""}
            onSave={async (title) => {
              if (!renaming) return;
              await data.renameMaterial(
                courseId,
                renaming.kind,
                renaming.id,
                title,
              );
              await refresh();
            }}
          />
          <ConfirmDialog
            open={deleting !== null}
            onClose={() => setDeleting(null)}
            title={`刪除「${deleting?.title ?? ""}」？`}
            description={
              deleting?.kind === "videos"
                ? "筆記會留著，但裡面指向這部錄影的時間點就不能播放。30 天內可以復原。"
                : "它的筆記也不會再出現。30 天內可以復原。"
            }
            confirm="刪除"
            danger
            onConfirm={async () => {
              if (!deleting) return;
              const { trash } = await data.deleteMaterial(
                courseId,
                deleting.kind,
                deleting.id,
              );
              if (playing?.video === deleting.id) setPlaying(undefined);
              toastDeleted(deleting.title, trash, reload);
              await refresh();
            }}
          />
          <ConfirmDialog
            open={removing}
            onClose={() => setRemoving(false)}
            title={`刪除「${course.info.title}」？`}
            description="投影片、錄影、筆記和考前複習會一起刪除。30 天內可以在課程列表的「最近刪除」復原。"
            confirm="刪除課程"
            danger
            onConfirm={async () => {
              const { trash } = await data.deleteCourse(courseId);
              toastDeleted(course.info.title, trash, () =>
                navigate(`/c/${encodeURIComponent(courseId)}`),
              );
              navigate("/");
            }}
          />
        </>
      )}
    </AppShell>
  );
}

/** Where to go once a job is done. */
function JobResult({
  job,
  courseId,
  firstDeck,
}: {
  job: Job;
  courseId: string;
  firstDeck?: Deck;
}) {
  const base = `/c/${encodeURIComponent(courseId)}`;
  const exam = job.params?.options?.exam;
  if (job.kind === "export")
    return (
      <DownloadSite courseId={courseId} job={job.id} className="mt-3 ml-6.5" />
    );
  if (job.params?.recording)
    return (
      <ButtonLink
        variant="outline"
        size="sm"
        className="mt-3 ml-6.5"
        to={`/record/${encodeURIComponent(job.params.recording)}`}
      >
        看逐字稿 <ArrowRight />
      </ButtonLink>
    );
  const to =
    job.kind === "exam" && typeof exam === "string"
      ? `${base}/exam/${encodeURIComponent(exam)}`
      : job.kind === "pipeline" && firstDeck
        ? `${base}/d/${encodeURIComponent(firstDeck.id)}/1`
        : null;
  return (
    to && (
      <ButtonLink variant="outline" size="sm" className="mt-3 ml-6.5" to={to}>
        {job.kind === "exam" ? "打開考前複習" : "開始讀"} <ArrowRight />
      </ButtonLink>
    )
  );
}
