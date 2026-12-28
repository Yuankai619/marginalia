import { lazy, Suspense } from "react";
import { Navigate, Route, Routes } from "react-router-dom";
import { LoadingState } from "./components/ui/states";
import { data } from "./lib/data";
import { CourseHome } from "./pages/CourseHome";
import { Courses } from "./pages/Courses";

// The reader carries the markdown, KaTeX and chat code; the course pages do not need it.
const Reader = lazy(() =>
  import("./pages/Reader").then((m) => ({ default: m.Reader })),
);
const Exam = lazy(() =>
  import("./pages/Exam").then((m) => ({ default: m.Exam })),
);

const TranscriptPage = lazy(() =>
  import("./pages/TranscriptPage").then((m) => ({ default: m.TranscriptPage })),
);
const Recordings = lazy(() => import("./recordings/Recordings"));
const Results = lazy(() => import("./recordings/Results"));
const Library = lazy(() => import("./recordings/Library"));

export function App() {
  return (
    <Routes>
      <Route path="/" element={<Courses />} />
      {data.mode === "local" && (
        <>
          <Route
            path="/record"
            element={
              <Suspense fallback={<LoadingState />}>
                <Recordings />
              </Suspense>
            }
          />
          <Route
            path="/record/:id"
            element={
              <Suspense fallback={<LoadingState />}>
                <Results />
              </Suspense>
            }
          />
          <Route
            path="/voiceprints"
            element={
              <Suspense fallback={<LoadingState />}>
                <Library />
              </Suspense>
            }
          />
        </>
      )}
      <Route path="/c/:courseId" element={<CourseHome />} />
      <Route
        path="/c/:courseId/d/:deckId/:slide"
        element={
          <Suspense
            fallback={<LoadingState label="開啟閱讀器" className="h-dvh" />}
          >
            <Reader />
          </Suspense>
        }
      />
      <Route
        path="/c/:courseId/exam/:examId/:tab?"
        element={
          <Suspense
            fallback={<LoadingState label="開啟考前複習" className="h-dvh" />}
          >
            <Exam />
          </Suspense>
        }
      />
      {data.mode === "static" && (
        <Route
          path="/c/:courseId/v/:videoId"
          element={
            <Suspense
              fallback={<LoadingState label="讀取逐字稿" className="h-dvh" />}
            >
              <TranscriptPage />
            </Suspense>
          }
        />
      )}
      <Route path="*" element={<Navigate to="/" replace />} />
    </Routes>
  );
}
