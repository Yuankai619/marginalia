import { Pencil } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { data } from "@/lib/data";
import type { Course } from "@/lib/types";
import { errorMessage } from "@/lib/utils";
import {
  type Recording,
  RecordingError,
  type Result,
  request,
  type Speaker,
  sessionPath,
  type Voiceprint,
} from "./api";
import { useAsk } from "./ask";
import { field } from "./Recorder";

export function EditRecording({
  recording,
  reload,
}: {
  recording: Recording;
  reload: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [title, setTitle] = useState(recording.title);
  const [course, setCourse] = useState(recording.course);
  const [courses, setCourses] = useState<Course[]>([]);
  const original = courses.find((c) => c.id === recording.course)?.title ?? "";
  const [courseName, setCourseName] = useState(original);
  const moving = course !== recording.course;
  async function edit() {
    setBusy(true);
    try {
      const list = await data.courses();
      setCourses(list);
      setTitle(recording.title);
      setCourse(recording.course);
      setCourseName(list.find((c) => c.id === recording.course)?.title ?? "");
      setOpen(true);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  async function save(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      await request(sessionPath(recording.id), "PATCH", {
        title: title.trim(),
        course,
      });
      if (!moving && courseName.trim() !== original)
        await request(`/courses/${encodeURIComponent(course)}`, "PUT", {
          title: courseName.trim(),
        });
      setOpen(false);
      const to = courses.find((c) => c.id === course)?.title;
      toast.success(moving && to ? `已移到「${to}」` : "已儲存");
      reload();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <Button size="sm" variant="outline" disabled={busy} onClick={edit}>
        <Pencil />
        改名或移動
      </Button>
      <DialogContent>
        <DialogTitle>改名或移動</DialogTitle>
        <form onSubmit={save} className="grid gap-4 text-sm">
          <label className="grid gap-1.5">
            錄製名稱
            <input
              maxLength={120}
              className={field}
              value={title}
              onChange={(e) => setTitle(e.target.value)}
            />
          </label>
          <label className="grid gap-1.5">
            所屬課程
            <select
              className={field}
              value={course}
              onChange={(e) => setCourse(e.target.value)}
            >
              {recording.originalCourse &&
                !courses.some(
                  (c) => c.id === recording.originalCourse?.course,
                ) && (
                  <option value={recording.originalCourse.course}>
                    {recording.originalCourse.title}（重建原課程）
                  </option>
                )}
              {courses.map((c) => (
                <option value={c.id} key={c.id}>
                  {c.title}
                </option>
              ))}
            </select>
          </label>
          {!moving && (
            <label className="grid gap-1.5">
              課程名稱（整門課一起改名）
              <input
                maxLength={120}
                className={field}
                value={courseName}
                onChange={(e) => setCourseName(e.target.value)}
              />
            </label>
          )}
          <div className="flex justify-end gap-2">
            <Button
              type="button"
              variant="ghost"
              onClick={() => setOpen(false)}
            >
              取消
            </Button>
            <Button
              disabled={
                busy || !title.trim() || (!moving && !courseName.trim())
              }
              type="submit"
            >
              {busy ? "儲存中…" : moving ? "移動並儲存" : "儲存"}
            </Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}

type SpeakerProps = {
  recording: string;
  speaker: Speaker;
  update: (result: Result) => void;
  busy: boolean;
  setBusy: (busy: boolean) => void;
};

export function Suggestion({
  recording,
  speaker,
  update,
  busy,
  setBusy,
}: SpeakerProps) {
  const { suggestion, undoConfirmation } = speaker;
  async function apply(change: object) {
    setBusy(true);
    try {
      const path = sessionPath(recording);
      update(
        await request<Result>(
          `${path}/speakers/${speaker.id}`,
          "PATCH",
          change,
        ),
      );
      if (undoConfirmation)
        toast.success("已復原確認。請檢查其他錄製中自動辨識的姓名。");
    } catch (e) {
      if (e instanceof RecordingError && e.status === 409) {
        try {
          const result = await request<Result>(
            `${sessionPath(recording)}/result`,
          );
          update(result);
          const current = result.speakers.find((s) => s.id === speaker.id);
          if (
            current?.suggestion !== suggestion ||
            current?.undoConfirmation !== undoConfirmation
          ) {
            toast.info("說話者資料已變更，已載入最新結果。");
            return;
          }
        } catch (refreshError) {
          toast.error(errorMessage(refreshError));
          return;
        }
      }
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  if (undoConfirmation) {
    return (
      <Button
        className="mt-1"
        size="sm"
        variant="outline"
        disabled={busy}
        onClick={() => apply({ undoConfirmation })}
      >
        復原確認並移除樣本
      </Button>
    );
  }
  if (!suggestion) return null;
  return (
    <div className="mt-1 grid gap-2 text-[0.8125rem]">
      <p className="break-words">
        可能是「{suggestion}」。加入本機聲紋庫前，請先取得本人同意。
      </p>
      <div className="flex flex-wrap gap-2">
        <Button
          size="sm"
          disabled={busy}
          onClick={() => apply({ confirmSuggestion: suggestion, enroll: true })}
        >
          確認並加入樣本
        </Button>
        <Button
          size="sm"
          variant="ghost"
          disabled={busy}
          onClick={() => apply({ dismissSuggestion: suggestion })}
        >
          不是
        </Button>
      </div>
    </div>
  );
}

export function EditSpeaker({
  recording,
  speaker,
  update,
  busy,
  setBusy,
}: SpeakerProps) {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState(speaker.name);
  const [role, setRole] = useState(speaker.role);
  const [enroll, setEnroll] = useState(false);
  const { ask, dialog } = useAsk();
  async function save(e: React.FormEvent) {
    e.preventDefault();
    const store = enroll && speaker.canEnroll;
    setBusy(true);
    try {
      let addTo: string | undefined;
      if (store) {
        const library = await request<Voiceprint[]>("/voiceprints");
        const known = library.find((p) => p.name === name.trim());
        if (known) {
          if (
            !(await ask({
              title: `聲紋庫已有「${known.name}」，是同一人嗎？`,
              description: "這次的聲音會加入既有樣本。",
              confirm: "是同一人，加入",
            }))
          )
            return;
          addTo = known.id;
        }
      }
      update(
        await request<Result>(
          `${sessionPath(recording)}/speakers/${speaker.id}`,
          "PATCH",
          {
            name:
              store || name.trim() !== speaker.name ? name.trim() : undefined,
            role: role.trim() !== speaker.role ? role.trim() : undefined,
            enroll: store,
            addTo,
          },
        ),
      );
      setOpen(false);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog
      open={open}
      // Not while saving: closing then would look like the voice was not stored.
      onOpenChange={(next) => !busy && setOpen(next)}
    >
      <Button
        size="icon-sm"
        variant="ghost"
        disabled={busy}
        aria-label={`編輯${speaker.name}`}
        onClick={() => {
          // Always from what is saved: consent given in an earlier, cancelled edit does not count.
          setName(speaker.name);
          setRole(speaker.role);
          setEnroll(false);
          setOpen(true);
        }}
      >
        <Pencil />
      </Button>
      <DialogContent>
        <DialogTitle>編輯說話者</DialogTitle>
        <form onSubmit={save} className="grid gap-4 text-sm">
          <label className="grid gap-1.5">
            姓名
            <input
              autoFocus
              disabled={busy}
              value={name}
              maxLength={120}
              onChange={(e) => setName(e.target.value)}
              className={field}
            />
          </label>
          <label className="grid gap-1.5">
            角色{speaker.roleInferred ? "（推測）" : ""}
            <input
              placeholder="例如：老師"
              disabled={busy}
              value={role}
              maxLength={40}
              onChange={(e) => setRole(e.target.value)}
              className={field}
            />
          </label>
          {speaker.suggestion && (
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={() => setName(speaker.suggestion ?? "")}
            >
              填入建議姓名「{speaker.suggestion}」
            </Button>
          )}
          {speaker.canEnroll ? (
            <label className="flex items-start gap-2 leading-6">
              <input
                className="mt-1.5"
                type="checkbox"
                disabled={busy}
                checked={enroll}
                onChange={(e) => setEnroll(e.target.checked)}
              />
              已取得本人同意，將聲紋存到本機，供下次錄製辨識
            </label>
          ) : (
            <p>
              {speaker.voiceprint
                ? "改名只套用到這次錄製。"
                : "單人語音太短或聲音不一致，無法儲存聲紋。"}
            </p>
          )}
          <div className="flex justify-end gap-2">
            <Button
              type="button"
              variant="ghost"
              disabled={busy}
              onClick={() => setOpen(false)}
            >
              取消
            </Button>
            <Button
              type="submit"
              disabled={
                busy ||
                !name.trim() ||
                (enroll && /^說話者 \d+$/.test(name.trim()))
              }
            >
              {busy ? "儲存中…" : "儲存"}
            </Button>
          </div>
        </form>
        {dialog}
      </DialogContent>
    </Dialog>
  );
}
