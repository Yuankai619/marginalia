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
};

export type Speaker = {
  id: string;
  name: string;
  role: string;
  roleInferred: boolean;
  match: "unknown" | "uncertain" | "automatic" | "manual";
  voiceprint: string | null;
  canEnroll: boolean;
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

export type Voiceprint = {
  id: string;
  name: string;
  createdAt: string;
  samples: number;
};

export const sessionPath = (id: string) =>
  `/recordings/${encodeURIComponent(id)}`;

export async function request<T>(
  path: string,
  method = "GET",
  data?: unknown,
): Promise<T> {
  const binary = data instanceof Blob;
  const response = await fetch(`/api${path}`, {
    method,
    body: binary ? data : JSON.stringify(data),
    headers: {
      "Content-Type": binary ? "application/octet-stream" : "application/json",
    },
    signal: AbortSignal.timeout(binary ? 20000 : 90000),
    cache: "no-store",
  }).catch(() => {
    throw new Error("無法連線到本機伺服器，請確認連線後重試。");
  });
  if (!response.ok) {
    const detail = (await response.json().catch(() => null))?.detail;
    throw new Error(
      typeof detail === "string" ? detail : "請確認輸入內容後重試。",
    );
  }
  return response.status === 204 ? (undefined as T) : response.json();
}
