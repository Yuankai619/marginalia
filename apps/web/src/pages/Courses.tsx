import {
  BookOpen,
  Film,
  Library,
  Mic,
  Plus,
  Presentation,
  Search,
} from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { AppShell } from "@/components/AppShell";
import { TrashList } from "@/components/course/TrashList";
import { Button, ButtonLink } from "@/components/ui/button";
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { Field } from "@/components/ui/input";
import { EmptyState, LoadingState, RetryButton } from "@/components/ui/states";
import { data } from "@/lib/data";
import type { Course } from "@/lib/types";
import { useTitle } from "@/lib/use-title";
import { errorMessage } from "@/lib/utils";

function CreateCourse({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const [title, setTitle] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const navigate = useNavigate();
  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!title.trim() || busy) return;
    setBusy(true);
    setError(null);
    try {
      const course = (await data.createCourse(title.trim())) as { id?: string };
      onOpenChange(false);
      setTitle("");
      if (course?.id) navigate(`/c/${encodeURIComponent(course.id)}`);
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <form onSubmit={submit} className="grid gap-4">
          <div className="grid gap-1.5">
            <DialogTitle>新增課程</DialogTitle>
          </div>
          <Field
            label="課程名稱"
            autoFocus
            maxLength={200}
            value={title}
            error={error}
            onChange={(event) => {
              setTitle(event.target.value);
              setError(null);
            }}
            placeholder="例如：作業系統"
          />
          <div className="flex justify-end gap-2">
            <Button
              type="button"
              variant="ghost"
              onClick={() => onOpenChange(false)}
            >
              取消
            </Button>
            <Button type="submit" disabled={!title.trim() || busy}>
              {busy ? "建立中…" : "建立課程"}
            </Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export function Courses() {
  const [query, setQuery] = useState("");
  const [courses, setCourses] = useState<Course[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  useTitle("我的課程");
  const load = useCallback(() => {
    setError(null);
    data.courses().then(setCourses, (reason) => setError(errorMessage(reason)));
  }, []);
  useEffect(load, [load]);
  const shown = courses?.filter((course) =>
    `${course.title} ${course.subtitle ?? ""}`
      .toLowerCase()
      .includes(query.trim().toLowerCase()),
  );
  return (
    <AppShell readOnly={!data.editable}>
      <div className="mx-auto w-full max-w-5xl px-4 py-10 sm:px-6 sm:py-14">
        <div className="flex flex-wrap items-end justify-between gap-4">
          <div>
            <h1 className="text-[1.625rem] font-semibold tracking-tight sm:text-[1.875rem]">
              我的課程
            </h1>
            <p className="mt-1.5 text-[0.875rem] text-muted-foreground">
              投影片、錄影和筆記放在一起讀
            </p>
          </div>
          {data.editable && (
            <div className="flex flex-wrap gap-2">
              {data.mode === "local" && (
                <ButtonLink variant="outline" to="/record">
                  <Mic /> 錄製
                </ButtonLink>
              )}
              {/* The empty page has its own, in the middle of it. */}
              {(!!courses?.length || error) && (
                <Button onClick={() => setCreating(true)}>
                  <Plus /> 新增課程
                </Button>
              )}
            </div>
          )}
        </div>
        {courses && courses.length > 3 && (
          <label className="mt-8 flex h-9 max-w-sm items-center gap-2 rounded-[6px] border border-border bg-card px-3 focus-within:border-foreground/40 focus-within:ring-2 focus-within:ring-ring/30">
            <Search className="size-4 text-muted-foreground" aria-hidden />
            <input
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder="搜尋課程"
              aria-label="搜尋課程"
              className="min-w-0 flex-1 bg-transparent text-[0.84375rem] outline-none"
            />
          </label>
        )}
        <div className="mt-8">
          {error ? (
            <EmptyState
              tone="error"
              icon={Library}
              title="無法讀取課程"
              description={error}
              action={<RetryButton onClick={load} />}
            />
          ) : !shown ? (
            <LoadingState label="讀取課程" />
          ) : !courses?.length ? (
            <EmptyState
              icon={Library}
              title="還沒有課程"
              description={
                data.editable
                  ? "新增一門課，再把投影片和錄影放進去。"
                  : "這個網站還沒有公開的課程。"
              }
              action={
                data.editable && (
                  <Button onClick={() => setCreating(true)}>
                    <Plus /> 新增課程
                  </Button>
                )
              }
            />
          ) : !shown.length ? (
            <EmptyState
              icon={Search}
              title="找不到符合的課程"
              action={
                <Button variant="outline" onClick={() => setQuery("")}>
                  清除搜尋
                </Button>
              }
            />
          ) : (
            <ul className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
              {shown.map((course, index) => (
                <li
                  key={course.id}
                  className="rise-in"
                  style={{ animationDelay: `${Math.min(index, 6) * 40}ms` }}
                >
                  <Link
                    to={`/c/${encodeURIComponent(course.id)}`}
                    className="group flex h-full flex-col rounded-[10px] border border-border bg-card p-5 shadow-edge outline-none transition-[border-color,box-shadow] hover:border-foreground/20 hover:shadow-floating focus-visible:ring-2 focus-visible:ring-ring/40"
                  >
                    <span className="grid size-9 place-items-center rounded-[8px] bg-brand-soft text-brand">
                      <BookOpen className="size-4.5" aria-hidden />
                    </span>
                    <h2 className="mt-4 text-[1rem] font-semibold leading-snug [overflow-wrap:anywhere]">
                      {course.title}
                    </h2>
                    {course.subtitle && (
                      <p className="mt-1 text-[0.8125rem] text-muted-foreground">
                        {course.subtitle}
                      </p>
                    )}
                    <div className="mt-auto flex flex-wrap gap-x-4 gap-y-1 pt-6 text-[0.78125rem] text-muted-foreground">
                      <span className="inline-flex items-center gap-1.5">
                        <Presentation className="size-3.5" aria-hidden />{" "}
                        {course.deckCount} 份投影片
                      </span>
                      <span className="inline-flex items-center gap-1.5">
                        <Film className="size-3.5" aria-hidden />{" "}
                        {course.videoCount} 部錄影
                      </span>
                    </div>
                  </Link>
                </li>
              ))}
            </ul>
          )}
        </div>
        <div className="mt-6">
          <TrashList version={courses} onRestored={load} />
        </div>
      </div>
      <CreateCourse open={creating} onOpenChange={setCreating} />
    </AppShell>
  );
}
