import { reportStatus } from "@/lib/session";

export type Recording = {
  id: string;
  course: string;
  title: string;
  kind: "audio" | "video";
  format: "webm" | "mp4" | "wav";
  createdAt: string;
  state: "recording" | "processing" | "ready" | "failed";
  nextChunk: number;
  bytes: number;
  job: string | null;
  video: string | null;
  mediaUrl: string | null;
  active?: boolean;
  protected?: boolean;
  originalCourse?: { course: string; title: string };
};

export type Speaker = {
  id: string;
  name: string;
  role: string;
  roleInferred: boolean;
  match: "unknown" | "uncertain" | "automatic" | "manual";
  voiceprint: string | null;
  canEnroll: boolean;
  suggestion?: string;
  undoConfirmation?: string;
};

export type Result = {
  speakers: Speaker[];
  segments: {
    start: number;
    end: number;
    text: string;
    speaker: string | null;
    uncertain: "short" | "ambiguous" | "overlap" | null;
  }[];
};

export type VoiceprintSample = {
  id: string;
  addedAt: string | null;
  source: {
    recording: string;
    title: string;
    speaker: string;
    recordedAt: string;
  } | null;
};

export type Voiceprint = {
  id: string;
  name: string;
  createdAt: string;
  samples: number;
};

export const sessionPath = (id: string) =>
  `/recordings/${encodeURIComponent(id)}`;

export class RecordingError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

export async function request<T>(
  path: string,
  method = "GET",
  data?: unknown,
  options?: { writer?: string | null; onHeaders?: (headers: Headers) => void },
): Promise<T> {
  const binary = data instanceof Blob;
  const response = await fetch(`/api${path}`, {
    method,
    body: binary ? data : JSON.stringify(data),
    headers: {
      ...(options?.writer ? { "X-Recording-Writer": options.writer } : {}),
      "Content-Type": binary ? "application/octet-stream" : "application/json",
    },
    signal: AbortSignal.timeout(binary ? 20000 : 90000),
    cache: "no-store",
  }).catch(() => {
    throw new Error("無法連線到本機伺服器，請確認連線後重試。");
  });
  reportStatus(response.status);
  if (!response.ok) {
    const detail = (await response.json().catch(() => null))?.detail;
    throw new RecordingError(
      response.status,
      typeof detail === "string" ? detail : "請確認輸入內容後重試。",
    );
  }
  options?.onHeaders?.(response.headers);
  return response.status === 204 ? (undefined as T) : response.json();
}

/** Processes a recording again from where it stopped; the captured file is kept through any failure. */
export async function processAgain(id: string) {
  const { nextChunk } = await request<Recording>(sessionPath(id));
  return request<Recording>(`${sessionPath(id)}/finish`, "POST", {
    chunks: nextChunk,
  });
}
