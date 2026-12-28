// Answers a page's requests from dist/, at the address the site is published under. Nothing goes to the network.
import { readdirSync, readFileSync } from "node:fs";
import { join, relative, sep } from "node:path";

export const base = "https://yuankai619.github.io/marginalia/";
const dist = join(import.meta.dirname, "../dist");

export function siteFiles() {
  const files = new Map();
  for (const entry of readdirSync(dist, {
    recursive: true,
    withFileTypes: true,
  })) {
    if (!entry.isFile()) continue;
    const path = join(entry.parentPath, entry.name);
    const url = base + relative(dist, path).split(sep).join("/");
    files.set(url.replace(/\/index\.html$/, "/"), path);
  }
  return files;
}

const types = {
  html: "text/html",
  js: "text/javascript",
  css: "text/css",
  svg: "image/svg+xml",
  webp: "image/webp",
  jpg: "image/jpeg",
  webm: "video/webm",
  mp3: "audio/mpeg",
  vtt: "text/vtt",
  woff2: "font/woff2",
};

/** `unexpected` hears about every request the site cannot answer itself. */
export function serve(page, files, unexpected) {
  return page.route("**/*", (route) => {
    const request = route.request();
    const path = files.get(request.url().split(/[?#]/)[0]);
    if (!path) {
      unexpected(request.url());
      return route.abort();
    }
    const body = readFileSync(path);
    const contentType = types[path.split(".").at(-1)];
    const headers = { "accept-ranges": "bytes" };
    // Players seek with range requests, which GitHub Pages answers too.
    const range = /bytes=(\d+)-(\d*)/.exec(request.headers().range ?? "");
    if (!range) return route.fulfill({ body, contentType, headers });
    const start = Number(range[1]);
    const end = range[2] ? Number(range[2]) : body.length - 1;
    headers["content-range"] = `bytes ${start}-${end}/${body.length}`;
    return route.fulfill({
      status: 206,
      body: body.subarray(start, end + 1),
      contentType,
      headers,
    });
  });
}
