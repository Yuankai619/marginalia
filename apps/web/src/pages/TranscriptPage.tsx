import { Captions, CircleAlert } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { useParams } from "react-router-dom";
import { AppShell } from "@/components/AppShell";
import { TranscriptList } from "@/components/reader/TranscriptList";
import { ButtonLink } from "@/components/ui/button";
import { EmptyState, LoadingState, RetryButton } from "@/components/ui/states";
import { VideoPlayer } from "@/components/VideoPlayer";
import { data } from "@/lib/data";
import type { CourseDetail, Transcript, VideoTime } from "@/lib/types";
import { useTitle } from "@/lib/use-title";
import { errorMessage } from "@/lib/utils";
import { videoSource } from "@/lib/video";

/** A whole recording to read, for an exported site: what no slide matches is said nowhere else in it. */
export function TranscriptPage() {
  const { courseId = "", videoId = "" } = useParams();
  return (
    <Page
      key={`${courseId}/${videoId}`}
      courseId={courseId}
      videoId={videoId}
    />
  );
}

function Page({ courseId, videoId }: { courseId: string; videoId: string }) {
  const [course, setCourse] = useState<CourseDetail | null>(null);
  const [lines, setLines] = useState<Transcript[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [playing, setPlaying] = useState<VideoTime>();
  const load = () => {
    setError(null);
    Promise.all([data.course(courseId), data.transcript(courseId, videoId)])
      .then(([next, transcript]) => {
        setCourse(next);
        setLines(transcript.segments);
      })
      .catch((reason) => setError(errorMessage(reason)));
  };
  // biome-ignore lint/correctness/useExhaustiveDependencies: load once per recording
  useEffect(load, []);
  const video = course?.videos.find((item) => item.id === videoId);
  const source = videoSource(course, courseId, videoId, data.editable);
  const parts = useMemo(
    () => (lines ?? []).map((line) => ({ ...line, video: videoId })),
    [lines, videoId],
  );
  const back = `/c/${encodeURIComponent(courseId)}`;
  useTitle(video?.title, course?.info.title);
  return (
    <AppShell
      readOnly={!data.editable}
      crumbs={[
        { label: course?.info.title ?? "課程", to: back },
        { label: video?.title ?? "逐字稿" },
      ]}
    >
      {error || (course && !video) ? (
        <EmptyState
          tone="error"
          icon={CircleAlert}
          title="讀不到逐字稿"
          description={error ?? "這門課沒有這部錄影。"}
          action={
            <>
              {error && <RetryButton onClick={load} />}
              <ButtonLink variant="ghost" to={back}>
                回到課程
              </ButtonLink>
            </>
          }
        />
      ) : !video ? (
        <LoadingState label="讀取逐字稿" />
      ) : (
        <div className="mx-auto w-full max-w-3xl px-4 py-8 sm:px-6 sm:py-10">
          <h1 className="text-[1.375rem] font-semibold tracking-tight [overflow-wrap:anywhere]">
            {video.title}
          </h1>
          {video.date && (
            <p className="nums mt-1 text-[0.875rem] text-muted-foreground">
              {video.date.replaceAll("-", "/")}
            </p>
          )}
          <div className="mt-5">
            {parts.length ? (
              <TranscriptList
                parts={parts}
                loading={false}
                failed={false}
                onRetry={load}
                hasRecording
                canPlay={() => source !== null}
                onTime={setPlaying}
              />
            ) : (
              <EmptyState icon={Captions} title="這部錄影沒有逐字稿" />
            )}
          </div>
        </div>
      )}
      {playing && video && source && (
        <VideoPlayer
          target={playing}
          src={source}
          title={video.title}
          captions={parts}
          onClose={() => setPlaying(undefined)}
        />
      )}
    </AppShell>
  );
}
