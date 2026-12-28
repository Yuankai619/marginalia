// Replaces apps/web/src/lib/video.ts. The app serves course files from the root; the demo sits in a folder.
import { siteUrl } from "@/lib/assets";
import * as app from "@/lib/video";

export * from "@/lib/video";

export function videoSource(...args: Parameters<typeof app.videoSource>) {
  const url = app.videoSource(...args);
  return url && siteUrl(url);
}
