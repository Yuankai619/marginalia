import type { CourseDetail, VideoTime } from "./types";

export function parseVideoLink(href: string): VideoTime | null {
  const match = /^video:([^?]+)\?t=(\d+(?:\.\d+)?)$/.exec(href);
  if (!match || match[0] !== href) return null;
  let video: string;
  try {
    video = decodeURIComponent(match[1]);
  } catch {
    return null;
  }
  // Python Unicode \w covers letters, numbers and underscore; mirror store.validate_id.
  if (!video || video.startsWith("-") || /[^\p{L}\p{N}_-]/u.test(video))
    return null;
  const time = Number(match[2]);
  return Number.isFinite(time) && time >= 0 ? { video, time } : null;
}

export function safeNoteUrl(href: string): string {
  if (parseVideoLink(href)) return href;
  if (!/^https?:\/\//i.test(href)) return "";
  try {
    const url = new URL(href);
    return ["http:", "https:"].includes(url.protocol) ? href : "";
  } catch {
    return "";
  }
}

export function videoSource(
  course: CourseDetail | null,
  courseId: string,
  videoId: string,
  editable: boolean,
): string | null {
  if (!course) return null;
  if (!editable) {
    const url = course.info.videoUrls?.[videoId];
    return url && /^https?:/i.test(safeNoteUrl(url)) ? url : null;
  }
  const source = course.videos.find((video) => video.id === videoId)?.source;
  if (
    !source ||
    source.startsWith("/") ||
    source.split("/").some((part) => part === "..")
  )
    return null;
  return `/files/${encodeURIComponent(courseId)}/${source.split("/").map(encodeURIComponent).join("/")}`;
}

export const formatTime = (seconds: number) =>
  seconds >= 3600
    ? timestampLabel(seconds)
    : `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, "0")}`;

/** `[mm:ss](video:<id>?t=<s>)`, `h:mm:ss` past an hour (docs/architecture.md, Note format). */
export const timestampLabel = (time: number) => {
  const seconds = Math.floor(time);
  const h = Math.floor(seconds / 3600);
  const mm = String(Math.floor((seconds % 3600) / 60)).padStart(2, "0");
  const ss = String(seconds % 60).padStart(2, "0");
  return h ? `${h}:${mm}:${ss}` : `${mm}:${ss}`;
};
export const timestampLink = ({ video, time }: VideoTime) =>
  `[${timestampLabel(time)}](video:${encodeURIComponent(video)}?t=${Math.floor(time)})`;

export function floatingPlayer(
  viewport: number,
  inset: number,
  small: boolean,
) {
  const width = small ? 260 : 440;
  const available = viewport - inset - 32; // 16px on either side
  return { width: Math.min(width, available), canMove: width < available };
}
