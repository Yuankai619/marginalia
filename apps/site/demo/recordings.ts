// Stands in for the recorder's three connections to the outside: the API, the microphone and IndexedDB.

import type * as Real from "../../web/src/recordings/api";
import { COURSE, meetings, people } from "./course";

export type Recording = Real.Recording;
export type Speaker = Real.Speaker;
export type Result = Real.Result;
export type Voiceprint = Real.Voiceprint;
export type VoiceprintSample = Real.VoiceprintSample;

type Kept = Recording & {
  duration: number;
  result: Result;
  voices: string[];
  polls: number;
};
type Print = Voiceprint & { voice: string; list: VoiceprintSample[] };

export const recordings: Kept[] = [];
const prints: Print[] = [];
let count = 0;
export function resetRecordings() {
  recordings.length = 0;
  prints.length = 0;
  count = 0;
}

export const sessionPath = (id: string) => `/recordings/${id}`;
export class RecordingError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}
const now = () => new Date().toISOString();

/** A finished recording of the next prepared meeting. A voice with a stored voiceprint gets its name. */
export function addRecording(title = "", kind: "audio" | "video" = "audio") {
  const meeting = meetings[count % meetings.length];
  const id = `demo-${++count}`;
  const voices = [
    ...new Set(meeting.lines.flatMap(([, , who]) => (who ? [who] : []))),
  ];
  const item: Kept = {
    id,
    course: COURSE,
    title: title || meeting.title,
    kind,
    format: "webm",
    createdAt: now(),
    state: "processing",
    nextChunk: 1,
    bytes: 1,
    job: id,
    video: `rec-${id}`,
    mediaUrl: `${import.meta.env.BASE_URL}files/${COURSE}/materials/${kind === "video" ? "meeting.webm" : "meeting.mp3"}`,
    duration: meeting.duration,
    voices,
    polls: 0,
    result: {
      speakers: voices.map((voice, i) => {
        const known = prints.find((print) => print.voice === voice);
        return {
          id: `s${i + 1}`,
          name: known?.name ?? `說話者 ${i + 1}`,
          role: people[voice].role,
          roleInferred: !!people[voice].role,
          match: known ? "automatic" : "unknown",
          voiceprint: known?.id ?? null,
          canEnroll: !known,
        };
      }),
      segments: meeting.lines.map(([start, end, who, text]) => ({
        start,
        end,
        text,
        speaker: who && `s${voices.indexOf(who) + 1}`,
        uncertain: who ? null : "short",
      })),
    },
  };
  recordings.unshift(item);
  return item;
}

export function editSpeaker(
  id: string,
  speakerId: string,
  change: { name?: string; role?: string; enroll?: boolean; addTo?: string },
) {
  const item = recordings.find((r) => r.id === id);
  const speaker = item?.result.speakers.find((s) => s.id === speakerId);
  if (!item || !speaker) throw new RecordingError(404, "找不到錄製紀錄");
  const next: Speaker = { ...speaker };
  if (change.name) {
    next.name = change.name;
    next.match = "manual";
  }
  if (change.role !== undefined) {
    next.role = change.role;
    next.roleInferred = false;
  }
  if (change.enroll) {
    const sample: VoiceprintSample = {
      id: `sample-${id}-${speakerId}`,
      addedAt: now(),
      source: {
        recording: id,
        title: item.title,
        speaker: speakerId,
        recordedAt: item.createdAt,
      },
    };
    let print = prints.find((p) => p.id === change.addTo);
    if (print) print.list.push(sample);
    else {
      print = {
        id: `voice-${id}-${speakerId}`,
        name: next.name,
        createdAt: now(),
        samples: 0,
        voice: item.voices[Number(speakerId.slice(1)) - 1],
        list: [sample],
      };
      prints.push(print);
    }
    print.samples = print.list.length;
    next.voiceprint = print.id;
    next.canEnroll = false;
  }
  item.result = {
    ...item.result,
    speakers: item.result.speakers.map((s) => (s.id === speakerId ? next : s)),
  };
  return item.result;
}

function voiceprints(path: string[], method: string, body: unknown) {
  const at = prints.findIndex((print) => print.id === path[1]);
  if (!path[1]) return prints.map((print) => ({ ...print }));
  if (at < 0) throw new RecordingError(404, "找不到聲紋");
  const print = prints[at];
  if (path[2] === "samples") {
    if (method === "GET") return [...print.list];
    print.list = print.list.filter((sample) => sample.id !== path[3]);
    print.samples = print.list.length;
    if (!print.samples) prints.splice(at, 1);
  } else if (path[2] === "merge") {
    const { source } = body as { source: string };
    const other = prints.findIndex((item) => item.id === source);
    print.list.push(...prints[other].list);
    print.samples = print.list.length;
    prints.splice(other, 1);
  } else if (method === "PATCH") print.name = (body as { name: string }).name;
  else prints.splice(at, 1);
}

function respond(path: string[], method: string, body: unknown) {
  if (path[0] === "voiceprints") return voiceprints(path, method, body);
  if (path[0] === "jobs") {
    const item = recordings.find((r) => r.id === path[1]);
    const progress = Math.min(0.95, (item?.polls ?? 1) * 0.45);
    return {
      id: path[1],
      course: COURSE,
      kind: "recording",
      state: "running",
      progress,
      message: progress < 0.6 ? "轉成逐字稿" : "分出說話者",
      steps: [],
    };
  }
  if (path[0] !== "recordings")
    throw new Error("示範裡不能用這個功能。安裝後就可以操作。");
  if (!path[1]) return [...recordings];
  const item = recordings.find((r) => r.id === path[1]);
  if (!item) throw new RecordingError(404, "找不到錄製紀錄");
  if (path[2] === "result") return item.result;
  if (path[2] === "speakers")
    return editSpeaker(
      item.id,
      path[3],
      body as Parameters<typeof editSpeaker>[2],
    );
  if (method === "DELETE") recordings.splice(recordings.indexOf(item), 1);
  else if (method === "PATCH") Object.assign(item, body);
  else if (item.state === "processing" && ++item.polls > 2)
    item.state = "ready";
  return { ...item };
}

export async function request<T>(
  path: string,
  method = "GET",
  body?: unknown,
  options?: { onHeaders?: (headers: Headers) => void },
): Promise<T> {
  await new Promise((resolve) => setTimeout(resolve, 60));
  const value = respond(path.split("/").filter(Boolean), method, body);
  options?.onHeaders?.(new Headers({ "X-Damaged-Recordings": "0" }));
  return value as T;
}
export const processAgain = (id: string) => request<Recording>(sessionPath(id));

// --- capture ---------------------------------------------------------------

/** Rises and falls like speech with pauses; there is no microphone behind it. */
const voice = (offset: number) =>
  ({
    fftSize: 32,
    getFloatTimeDomainData(values: Float32Array) {
      const t = performance.now() / 1000 + offset;
      const talking = Math.sin(t * 0.9) > -0.55;
      const level = talking
        ? 0.05 + 0.07 * Math.abs(Math.sin(t * 5.3) * Math.sin(t * 2.1))
        : 0.0008;
      for (let i = 0; i < values.length; i++)
        values[i] = i % 2 ? level : -level;
    },
  }) as unknown as AnalyserNode;

export type Source = {
  recorder: MediaRecorder;
  display?: MediaStream;
  microphone: AnalyserNode;
  system?: AnalyserNode;
  close: () => void;
};

/** A drawn meeting window, so the preview shows something without asking for the screen. */
function meetingWindow() {
  const canvas = document.createElement("canvas");
  canvas.width = 640;
  canvas.height = 360;
  const draw = canvas.getContext("2d");
  if (!draw || !canvas.captureStream) return null;
  let frame = 0;
  const paint = () => {
    draw.fillStyle = "#20292b";
    draw.fillRect(0, 0, 640, 360);
    const talking = Math.floor(frame++ / 12) % 3;
    for (const [i, name] of ["老師", "同學", "同學"].entries()) {
      const x = 20 + i * 205;
      draw.fillStyle = "#33413f";
      draw.fillRect(x, 85, 190, 150);
      draw.lineWidth = 4;
      draw.strokeStyle = i === talking ? "#84dac7" : "#33413f";
      draw.strokeRect(x, 85, 190, 150);
      draw.fillStyle = ["#d8a657", "#7fa8c9", "#b48ead"][i];
      draw.beginPath();
      draw.arc(x + 95, 145, 32, 0, 7);
      draw.fill();
      draw.fillStyle = "#fff";
      draw.font = "20px sans-serif";
      draw.textAlign = "center";
      draw.fillText(name, x + 95, 215);
    }
    draw.fillText("示範的線上會議", 320, 300);
  };
  paint();
  const timer = setInterval(paint, 100);
  return { stream: canvas.captureStream(10), stop: () => clearInterval(timer) };
}

export async function prepare(screen: boolean): Promise<Source> {
  await new Promise((resolve) => setTimeout(resolve, 500));
  const picture = screen ? meetingWindow() : null;
  const recorder = new EventTarget() as unknown as MediaRecorder;
  Object.assign(recorder, {
    state: "inactive",
    stop() {
      Object.assign(recorder, { state: "inactive" });
      recorder.dispatchEvent(new Event("stop"));
    },
  });
  return {
    recorder,
    display: picture?.stream,
    microphone: voice(0),
    system: screen ? voice(2) : undefined,
    close: () => picture?.stop(),
  };
}

export async function record(
  source: Source,
  _course: string,
  title: string,
  started: () => void,
  status: (text: string) => void,
  stopping: () => void,
) {
  Object.assign(source.recorder, { state: "recording" });
  started();
  const saved = setTimeout(() => status("已儲存到本機"), 2000);
  await new Promise((resolve) =>
    source.recorder.addEventListener("stop", resolve, { once: true }),
  );
  clearTimeout(saved);
  stopping();
  await new Promise((resolve) => setTimeout(resolve, 400));
  return addRecording(title, source.display ? "video" : "audio");
}

// --- spool: nothing is waiting to be uploaded --------------------------------

export const writerFor = () => true;
export const pendingParts = async () => ({ ids: [], held: new Set<string>() });
export const spool = async () => {
  throw new Error("示範裡沒有未上傳的錄製");
};
export const exclusive = <T>(_id: string, run: () => Promise<T>) => run();
