# Marginalia architecture

Marginalia turns lecture slides (pptx/pdf) and lecture recordings (mp4) into per-slide study notes.
Slides show on the left; notes on the right; every claim in a note links to the second of video where the
teacher said it. A local agent (the user's own Claude Code / Codex login, never an API key) answers questions
with the whole course as context.

## Two modes

| | `pnpm dev` (local) | `pnpm build` (deployed) |
| --- | --- | --- |
| Backend | Python FastAPI on 127.0.0.1:8765, Vite proxies `/api` and `/files` | none |
| Data | read/write files under `courses/` | static JSON + images exported into `apps/web/dist/` |
| Edit notes | yes | no (read-only) |
| Agent chat / generation | yes | hidden |
| Video | served from `courses/<c>/materials` with Range support | `course.json` `videoUrls[<video>]` if set, else timestamps show as text |

A third way to run it is the desktop app (`apps/desktop`, Rust + GPUI): the local mode's features and the same data on
disk, over a backend it starts itself with `python -m marginalia desktop`. That backend takes a random port on
127.0.0.1 and requires `Authorization: Bearer <token>` on every request; the HTTP API below is otherwise the same.
See [desktop.md](desktop.md), and [desktop-parity.md](desktop-parity.md) when changing a feature of either app.

The frontend picks its data adapter from `import.meta.env.VITE_MARGINALIA_MODE` (`local` | `static`).

A private server (`deploy/`) runs the local mode as one container: FastAPI also serves a `VITE_MARGINALIA_MODE=local`
build, behind the login described in [Private server](#private-server).

## Repo layout

```
apps/web/                 Vite + React 19 + TS + Tailwind 4 + shadcn (same stack as open-slide)
apps/desktop/             desktop app, Rust + GPUI (desktop.md)
crates/                   its parts without a UI: backend process, API client, media, updates
apps/site/                Static bilingual product site for GitHub Pages. Never exports courses.
  demo/                   The playable demo: apps/web's own pages, with the API, recording and router answered from
                          memory. `vite.config.mjs` lists every module it swaps.
  media/                  Scripts that draw the demo's slides and recordings, and take the site's pictures from it.
server/                   Python 3.12, uv
  marginalia/
    config.py store.py    paths, on-disk layout helpers (read store.py docstring first)
    ingest.py             scan materials/, unpack zips, register decks + videos
    slides.py             pptx/pdf -> PDF -> webp slides + per-slide text
    media.py              ffmpeg helpers
    names.py              path names from outside, judged as text before any lookup (rules in its docstring)
    programs.py           finds the programs above and the model CLIs, and where they run (rules in its docstring)
    transcribe.py         faster-whisper, local, multilingual (en + zh)
    speech_model.py       first download of the speech model: progress, cancelling, what went wrong
    align.py              which slide is on screen when (frame matching + Viterbi)
    pipeline.py           scan -> render -> align -> transcribe -> generate -> review, as a job
    llm/claude.py         one-shot calls through the local Claude Code login (claude-agent-sdk)
    llm/codex.py          one-shot calls through `codex exec` (optional second engine)
    llm/accounts.py       detect logged-in Claude / Codex accounts
    notes/                note writer, reviewer agents, prompts
    exam/                 exam prep: handout, quiz, grading (see Exam prep)
    agents/               chat: Q&A, interview, on-demand review (streaming)
    jobs.py               background job runner + progress events
    api.py                FastAPI app
    desktop.py            the same app for the desktop: token over stdin, random port, ends with its parent
    auth.py webapp.py     private server only: login, serving the built web app
    disk.py gpu.py        private server only: disk reserve for uploads, Whisper on a shared GPU
    reader.py             prebuilt static reader for exports, instead of Node.js (private server and desktop app)
    cancel.py             lets code deep inside a job notice that the job was cancelled
    export.py             static export used by `pnpm build`
    cli.py                `uv run marginalia <cmd>`
courses/                  user data, git-ignored (see store.py for the layout)
scripts/dev.mjs           runs uvicorn + vite together
deploy/                   container image and scripts for a private server (deploy/README.md)
```

## Course data on disk

See the docstring at the top of `server/marginalia/store.py`. Key points:

- `courses/<c>/materials/` raw drops. Any folder structure; zips are unpacked to `materials/_extracted/`.
- `courses/<c>/generated/` everything rebuildable (slides, transcripts, alignment, reviews).
- `courses/<c>/notes/<deck>/NNN.md` the notes. This is the user's work: never overwrite a note whose
  frontmatter `status` is `edited` unless the user asks.
- IDs: deck and video ids are slugs of the file name (`l1-operating-systems-a-recap`, `os20260916`); slide
  index is 1-based; files use 3-digit names (`007.md`, `007.webp`).
- `store.py` 集中驗證 deck/video id 為單一 slug（字母、數字、底線、連字號，不能以連字號開頭）；
  來源必須使用相對路徑，解析 symlink 後仍在該課程的 `materials/`。輸出與讀取路徑在操作前解析，
  必須留在課程的對應 `generated/`、`notes/`、`chats/` 根目錄。
- 從外面來的路徑名稱（ZIP 成員、上傳的資料夾、助教要讀的檔案、閱讀器清單）先由 `names.relative` 只看文字判斷：絕對路徑、
  磁碟代號、UNC、反斜線、`..` 和 Windows 保留名稱一律拒絕，三個系統用同一套規則。通過後才碰檔案系統，因為在 Windows
  光是解析 `//host/share` 就會連到那台主機。`confined_path` 也先確認磁碟或主機和根目錄相同、沒有 `..`，才解析路徑。
  已經在磁碟上的檔名（manifest 的 `source`、`/files`）只走後者，因為 Linux 允許的檔名比較多。
- manifest 的素材項目新增 `mtimeNs`，與 `size` 一起判斷來源是否更新；mtime 推測的 `date` 只用於
  對齊的軟性 prior，不排除未來日期的簡報。取樣影格等比縮放並補黑邊至 384×216，裁框採候選簡報的
  實際 `width/height`，未知比例時保留亮框。
- `transcript.json` 新增 `sourceFingerprint: {source, size, mtimeNs}`；只有指紋與目前來源相同才可續跑略過。
  舊逐字稿沒有指紋時需要重新轉錄；暫存 `audio.wav` 也由 `audio.source.json` 的相同指紋綁定來源。
  轉錄輸出拒絕 leaf symlink；抽音訊在已驗證的 generated 目錄以獨占方式建立隨機暫存檔，
  ffmpeg 寫入已開啟的檔案描述符，再原子替換輸出，不從輸出別名推導 `.part.wav`。
  共用寫檔 helper 逐層以 `O_NOFOLLOW` 開啟父目錄，以 `O_EXCL` 建立暫存檔；替換與清理均使用固定的
  目錄描述符，避免驗證後父目錄遭置換時跟隨新 symlink。轉錄暫存清理也使用同樣的目錄開啟方式。
  操作時使用既定根路徑作邊界，不再重新解析可遭置換的 root；影格快取也寫入已開啟的描述符，
  不讓 NumPy 由輸出名稱推導另一個檔名。
  上傳也使用 store 的 `exclusive_output`：由相同的固定目錄 fd helper 建立父目錄，以
  `O_CREAT | O_EXCL | O_NOFOLLOW` 建立新檔，寫入與失敗清理均沿用該 fd；同名檔案加序號而不覆寫。
  `frames.npz` 儲存相同的 `source`、`size`、`mtimeNs` 與裁框候選 `aspects`、快取格式 `version`；
  任何欄位不符或缺少時重新取樣，並保存 `numbers` 頁碼圖樣以區分動畫內容相似的頁面。
  頁碼區必須有局部對比；沒有足夠投影片 ink 的影格停用頁碼加分，空畫面不能單靠頁碼命中投影片。
- 整門課的 pipeline 轉錄全部尚未完成的媒體；指定 deck 時仍納入音訊與沒有任何有效 deck 匹配的媒體，
  避免視覺對齊失敗造成口述內容遺失。

## Note format

Format v2 (2026-11-03): notes are written for students with no background, so they lean on structure, diagrams
and highlights.

````markdown
---
slide: 7
title: Roles of Operating System (OS)
status: generated        # generated | reviewed | edited | skipped
sources:
  - os20260916@846-1062   # video@start-end seconds the slide was on screen
partial: true            # optional: written while the transcript or alignment was still pending
inputs: 3f9a1c0b2d4e       # with partial: fingerprint of the ranges and transcript lines this slide used
untaught: true           # optional: unshown or skimmed slide, written from slides only; also stores inputs
updatedAt: 2026-11-03T10:00:00+08:00
---

> [!IMPORTANT]
> 作業系統是應用程式和硬體之間的一層軟體，==應用程式要用硬體都得經過它== [14:28](video:os20260916?t=868)。

## 三個角色

- **Transparency**（透明性）：寫程式的人不用管硬體怎麼分配……

```mermaid
flowchart TD
  A["應用程式"] --> B["作業系統"] --> C["硬體"]
```

## 補充
……
````

- Status: a note without a `status` (a hand-written file) counts as `edited`. Generation never overwrites `edited`
  notes unless the CLI's `--force` is given (jobs created over HTTP drop `force`), and every generated/reviewed write is a compare-and-swap on the file content.
- Slides in an aligned deck with no video ranges are written from the slide image, text and speaker notes,
  with neighbouring titles/outline as context. They keep `status: generated` (then `reviewed`), add
  `untaught: true` and an `inputs` fingerprint, and start with an IMPORTANT callout:
  「本頁課堂未講解，以下根據投影片整理。」 They have no video timestamp links or invented classroom claims.
  Review checks slide consistency and coverage rather than requiring transcript evidence. The reader uses the
  existing callout renderer; final untaught notes are exported normally, with the disclosure in their body.
  Before generated/revised writes, video citations are stripped from inline links (including titles), reference
  links/definitions, autolinks and HTML anchors. A separate conservative check also detects escaped/entity-encoded
  `video:` schemes; any residue keeps the note `generated` with a blocking review finding. Such unprotected
  untaught notes are omitted from static export until fixed; edited notes remain authored content.
- When a writer or reviser returns `SKIP` while using recordings (the teacher merely flipped past a slide or
  discussed something else), retry once with the slide image/text, notes and outline only. This second writer
  may keep `status: skipped` only for blank, title-only or chapter-divider slides; substantive slides get the
  same untaught notes and disclosure described above. Model classification uses the image as well as text;
  empty extracted text alone does not identify a blank slide.
- A fallback note has `sources: []`, `untaught: true`, and the original material's `inputs` fingerprint, including
  its actual ranges/transcript, even though they are excluded from the fallback prompt. Partial material keeps
  `partial: true`. Review retains that fingerprint rather than consuming later recording changes.
- Resume refreshes unprotected `untaught` notes only when `inputs` changes. New video ranges or changed
  transcript lines retry the regular writer, restoring timestamps when it explains the slide; a further SKIP
  falls back to slides again. Old skipped notes without `untaught` are migrated once, even when they already
  have a partial fingerprint. New blank/title/divider skips keep `untaught` and `inputs`, so unchanged resume
  costs no model calls. Edited/hand-written notes remain protected.
- A course without recordings (or with audio only), or a deck that no aligned video shows, gets final slide-only
  notes (no `partial`). A partial note is regenerated only when its `inputs` fingerprint changes. It is computed
  from content (this slide's ranges and transcript lines, whether they are complete, which videos are still pending),
  not file times, so the pipeline re-writing an identical alignment does not make every run call the model again.
- Notes longer than the review limit (20,000 chars) are only rule-checked, never rewritten by the reviewer.
- Timestamp links are plain markdown links with the `video:` scheme: `[mm:ss](video:<videoId>?t=<seconds>)`
  (`h:mm:ss` past an hour; `t` is whole seconds and the label is that same value). The UI renders them as chips
  that seek the player.
- Writing rules for notes live in `server/marginalia/notes/style.md` (owned by the notes card).

Markdown extensions (frontend and backend contract):

| Use | Syntax | Rendering |
| --- | --- | --- |
| Flowchart, architecture, state, sequence diagrams | ```` ```mermaid ```` block: `flowchart`, `sequenceDiagram`, `stateDiagram-v2`, `classDiagram`, `block-beta`; node text may be zh-TW | mermaid → SVG, follows light/dark theme; on a syntax error show the source plus the error instead of breaking the page; click to enlarge |
| Images (drawings, screenshots, SVG diagrams) | `![caption](assets/<file>.svg)`, files in `notes/<deck>/assets/` (flat, no subfolders), png/jpg/webp/svg; the editor uploads pasted or dropped images through `POST …/assets` | `<img>` (SVG always as img, never inline, so no scripts), caption shown below; click to enlarge. Any other `src` renders as its caption text |
| Highlight | `==text==` | `<mark>` |
| Bold | `**term**` (a term where it is first defined, the key words of a conclusion) | bold |
| Callouts | GitHub alerts `> [!NOTE]`, `> [!TIP]`, `> [!IMPORTANT]`, `> [!WARNING]`, `> [!CAUTION]` | blocks labelled 補充說明, 小技巧, 重點, 注意, 易混淆 |
| Comparison | GFM table | table, scrolls sideways on narrow screens |
| Math | `$...$`, `$$...$$` | KaTeX |
| Self-check answers | `<details><summary>答案</summary>…</details>` | collapsible; the only raw HTML allowed, everything else is sanitized |

Review records (`generated/reviews/<deck>/NNN.json`):

```json
{ "findings": [ { "reviewer": "correctness", "severity": "high", "quote": "…", "problem": "…", "fix": "…" } ],
  "reviewedHash": "…", "noteHash": "…", "revised": true, "unresolved": [], "reviewedAt": "…", "errors": {} }
```

`reviewedHash` is `sha256(body.strip())[:16]` of the text the reviewers read, `noteHash` of the text the review
left on disk; `findings` describe the former, `unresolved` (high/medium rule findings still open) the latter. Ignore
a record whose hashes match neither the current note body.

## Alignment format (`generated/alignment.json`)

```json
{ "videos": { "os20260916": { "step": 2.0, "region": [x0, y0, x1, y1], "frameSize": [384, 216] } },
  "segments": [ { "video": "os20260916", "start": 846.0, "end": 1062.0, "deck": "l1-…", "slide": 7,
                  "score": 0.71, "manual": false } ] }
```

`deck`/`slide` are `null` for stretches where no slide is visible. `manual: true` segments come from the UI and
survive re-alignment.

## HTTP API (local mode)

All JSON. Errors: `{"detail": "<繁中訊息>"}` with a 4xx/5xx status.

有副作用的請求會驗證 `Origin`；預設允許 `http://localhost:5173`、
`http://127.0.0.1:5173`，並始終允許同源及未附 `Origin` 的本機 CLI 請求。
可在啟動時用 `MARGINALIA_ALLOWED_ORIGINS` 取代預設清單，以逗號分隔完整來源
（含協定、主機與必要的連接埠，不含路徑、結尾斜線或萬用字元）；項目前後空白與空項目會忽略。
設定為空字串時，僅允許同源及未附 `Origin` 的請求。變更設定後須重啟開發伺服器。

透過 Tailscale 存取時，例如：

```sh
MARGINALIA_ALLOWED_ORIGINS="http://localhost:5173,http://127.0.0.1:5173,http://100.81.100.96:5173" pnpm dev -- --host 100.81.100.96
```

Vite 仍將 `/api`、`/files` 代理至 `127.0.0.1:8765`；後端維持只監聽 loopback。
API 的 TrustedHost 會額外允許設定清單內的主機名稱，支援 Vite 保留原始 Host 的代理方式；
Origin 比對仍須符合清單中的協定、主機與連接埠，或與請求同源。

| Method | Path | Body / query | Returns |
| --- | --- | --- | --- |
| GET | `/api/health` | | `{mode:"local", version, login:bool}`; `login` says whether this backend requires signing in |
| POST / DELETE | `/api/desktop/pause` | | 204; desktop backend only. POST: nothing new starts until DELETE, 409 (changing nothing) while a job, a save or an answer is under way, or any recording is still in state `recording`, also when `active` is false |
| GET | `/api/courses` | | `[{id,title,subtitle,deckCount,videoCount,updatedAt}]` |
| POST | `/api/courses` | `{id?, title}` | course; 409 when another course has this title. Without `id`, a taken slug gets a number |
| GET | `/api/courses/{c}` | | `{info, decks:[deck], videos:[video], status}`; each deck adds `noteCount` and `stale` (its pictures are from an older file), each video `transcriptStatus: "done"|"pending"` |
| PUT | `/api/courses/{c}` | partial `course.json` | `info`; 409 when another course has this title |
| POST | `/api/courses/{c}/upload` | multipart `files`, optional `folder` | `{saved:[path], rejected:[{name,reason}], unchanged:[name], manifest, scanFailed?}` (runs a scan). Unsupported types and broken ZIPs are rejected one by one; the rest are kept. A file the course already has byte for byte is `unchanged`, so sending again after a lost answer adds nothing. `scanFailed`: the files are saved, only the scan has to be repeated |
| POST | `/api/courses/{c}/scan` | | manifest |
| DELETE | `/api/courses/{c}` | | `{trash: token}`; see Trash |
| PUT | `/api/courses/{c}/decks/{d}`, `/videos/{v}` | `{title}` | the manifest entry; only the shown name changes, a rescan keeps it |
| DELETE | `/api/courses/{c}/decks/{d}`, `/videos/{v}` | | `{trash: token}` |
| GET | `/api/trash` | | `[{token,kind,title,course,courseTitle,deletedAt}]`, newest first, then `{token,damaged:true}` entries |
| POST | `/api/trash/{token}/restore` | | `{kind,title,course}`; 409 when something took its place |
| GET | `/api/courses/{c}/export` | | `{contents, version, latest:{job,createdAt,base,size}|null}`: what an export would publish now, a name for exactly that, and the finished one that can still be downloaded |
| GET | `/api/courses/{c}/export/{job}` | | that job's ZIP; 410 once the course would no longer publish the same content |
| GET | `/api/courses/{c}/decks/{d}` | | `{deck, slides:[{index,title,text,speakerNotes,image,thumb,ranges:[{video,start,end}],note:{status,updatedAt}|null}]}` |
| GET | `/api/courses/{c}/decks/{d}/notes/{i}` | | `{markdown, meta, review|null, version}` |
| PUT | `/api/courses/{c}/decks/{d}/notes/{i}` | `{markdown, version}` | `{meta, version}`; sets `status: edited`; 409 see Versions |
| POST | `/api/courses/{c}/decks/{d}/assets` | multipart `file` (png/jpg/webp/svg, ≤ 10 MB; content must match the extension; SVG is parsed and must be a plain drawing: allowlisted elements, no event handlers, no references outside the file, no DOCTYPE other than the W3C SVG ones, no entities or processing instructions, CSS checked after unescaping) | `{path:"assets/<name>-<sha256[:10]>.<ext>"}`, saved to `notes/<d>/assets/`; 422 for a rejected file |
| GET | `/api/courses/{c}/videos/{v}/transcript` | `?from=&to=` seconds | `{segments:[{start,end,text}], partial:bool}` |
| GET | `/api/courses/{c}/alignment` | | alignment.json |
| PUT | `/api/courses/{c}/alignment/segments` | `{video,start,end,deck,slide}` | alignment.json (adds a manual segment, replacing the automatic ones it covers) |
| GET | `/files/{c}/{path}` | | file under the course dir; `materials/` videos support HTTP Range. Paths are confined to the course dir. `generated/export/` is a 404: ZIPs are only given out by the export route, which checks them |
| POST | `/api/courses/{c}/jobs` | `{kind, decks?, videos?, slides?, options?}` | `{id}` |
| GET | `/api/jobs` | `?course=` | `[job]` |
| GET | `/api/jobs/{id}` | | job |
| POST | `/api/jobs/{id}/cancel` | | job |
| GET | `/api/events` | SSE | `event: job` `data: job` on every progress change |
| GET | `/api/agents/accounts` | | `[{id, provider:"claude"|"codex", label, plan?, loggedIn, models:[{id,label}], efforts:[...], loginCommand?}]` |
| POST | `/api/agents/chat` | see below | SSE stream |
| GET | `/api/courses/{c}/chats` | | `[{id,title,mode,updatedAt}]` |
| GET | `/api/courses/{c}/chats/{id}` | | `{id,title,mode,messages}` |

`job` = `{id, course, kind, state:"queued"|"running"|"done"|"failed"|"cancelled", progress:0..1, message,
steps:[{name,state,progress,message}], createdAt, startedAt?, finishedAt?, error?}`.
Job kinds: `pipeline` (everything for the given decks; `options.review: true` runs the note checks at the end),
`scan`, `render`, `align`, `transcribe`, `generate`, `review`, `exam` (see Exam prep), `recording` (see Local
recording) and `export` (builds the static reader for this course into one ZIP per job; it needs Node.js and the
installed web packages, or a reader built beforehand, see Export without Node.js, and never touches
`apps/web/dist`). Export options: `version` and `videoUrls` as the user saw them (required, see Confirmed export), `base` (default `/`) and
`exclude: {transcripts, speakerNotes, edited, editedSections, exams:[id]}`; unknown keys are a 422.
`error` is written for the user: `errors.JobError` messages pass through, anything else becomes a generic sentence
and the traceback goes to the server log. A full disk is a 507 on any route.

### Trash

Deleting from the UI moves things to `courses/.trash/<token>/` so it can be undone: courses, decks, videos, exams and
exam uploads. `.trash` is not a course and is never exported.

- An entry holds everything that belongs to the item: for a deck or video the source file, `generated/`, `notes/`,
  review records, its manifest entry and its alignment. Nothing stays behind for a new file of the same name to pick up.
  A recorded video or its course also takes the recording's session folder along (`recordings/sync.py`); voiceprints
  are separate and stay. A course that is being recorded into cannot be deleted (409).
- While an entry exists its id is reserved (manifest `retired: {deck:[id], video:[id]}` keeps removed ids for good; a plain list from before counts for both), so new material never gets
  the id of something that can come back. Restoring puts things back under the course they came from (`uid` in
  `course.json`), and answers 409 with what to restore first when the parent is itself in the trash.
- `meta.json` names what the entry is; where its parts go is derived from that, never read from a path in the record.
  Moves are journaled: a full disk or a crash in the middle leaves the item either deleted or in place.
- Entries older than 30 days are removed at startup and at the next deletion. Unreadable ones are left alone and
  listed as `{token, damaged:true}`.
- 409 while a job of that course is queued or running, or while something is being written to it. Every POST/PUT below
  `/api/courses/{c}/` holds the course through a middleware, chat for the whole reply. **A new writer that does not go
  through those routes (a recorder, for example) must wrap its work in `activity.hold(course_id)`.**

### Versions

A note or handout section is read with a `version` naming its exact text. The editor sends it back when saving; when
the saved text is another one by then, the server writes nothing and answers 409 with
`{detail, current:{markdown, meta, version}|null}` (`null`: it was deleted). The UI shows both texts and lets the user
choose. `version: null` means "there was nothing yet"; leaving the field out skips the check (scripts only). Saving
the very same text again always succeeds.

#### Unsaved text

Every editor (page notes, handout sections) goes through `apps/web/src/lib/drafts.ts`; pages use it through
`use-drafts.ts` and never touch the stored drafts themselves. The rules:

- **Whose it is.** A draft belongs to one thing and to the tab it was typed in. Things are named by `uid`s
  (`course.json`, `exam.json`; written when created or first read), so another course or exam that takes over the name
  never sees it. Tabs do not write to each other's drafts.
- **What is kept.** Every change on screen is stored at the same moment, with the version it was written on. An image
  that is still uploading is stored as the text it replaced, also when it was put over another one still uploading.
- **Moving to another tab.** Only when the first tab is certainly gone: each tab holds a Web Lock for as long as its
  page exists, however busy it is. No timeouts. Without Web Locks (plain http from another device) nobody can tell, so
  the text is offered as a copy; the original is removed once that copy is saved, unless it was typed on since. A first
  tab that turns out to be open stores what it shows again as soon as it sees the removal.
- **Replacing.** Saving names the version it was written on, and a conflict is always the user's choice. Text given up
  there can be brought back only while nothing newer has been typed in its place. Unsaved text of a handout section that
  is gone (the handout was generated again with fewer) moves to a new last section, which is saved like any other.
  An in-flight save can move its draft only while the original edit is still open. Check before and after refreshing
  the handout. Reopening the same section starts a new edit.

Mock exam answers and the exam setup form are also kept under the exam's `uid`.

The desktop app follows the same rules in `apps/desktop/src/drafts.rs`, with one file per draft in the app's own data
folder. There are no tabs, but there may be several courses folders, also copies of each other: every name starts with
the courses folder's path. A page takes that name from the course it has loaded and keeps it while it is open. Handing in
a mock exam removes the stored answers only while they are still the ones that were sent. Change a rule in both places,
and their tests, which have the same names.

Chat request:

```json
{ "course": "operating-system", "chatId": null, "mode": "qa",          // qa | interview | review
  "account": "claude", "model": "sonnet", "effort": "medium",
  "context": { "deck": "l1-…", "slide": 7,
               "selection": { "text": "…selected text…", "source": "note" },   // optional
               "region": { "x": 0.1, "y": 0.2, "w": 0.3, "h": 0.25 } },        // optional, fraction of slide
  "message": "這裡的 middleware 是什麼意思？" }
```

SSE events: `{"type":"start","chatId"}`, `{"type":"text","delta"}`, `{"type":"tool","title","detail"}`,
`{"type":"done","chatId","usage"?}`, `{"type":"error","message"}`.

Claude 與 Codex 共用 `marginalia.agents.prompts.build_system(course, mode, deck, slide, selection, region)`。
伺服器先驗證課程路徑，再預載可見簡報的投影片正文、講者備註、各頁筆記及影片逐字稿
（包含轉錄中的 partial 檔）；逐字稿保留影片與時間連結。system prompt 統一上限為 120,000 字元，
優先保留當頁、筆記、對齊至當頁的逐字稿、選取文字與圈選情境，其餘預算分配給整課資料，截斷會明示。
Codex 沒有讀檔工具，所有可用課程 context 都必須由這份 prompt 提供。

## Static export (`pnpm build`)

### Confirmed export

`export.py` is the only place that decides what is public, for the dialog, the ZIP and `pnpm build` alike. It writes
what is explicitly listed there and nothing else, titles and metadata included.

- A deck that is not converted yet publishes nothing: no page, title, notes or alignment. The dialog names it. An exam
  of which nothing can be published leaves no title either.
- `version` covers the content of every file and the list the user is shown. Starting an export sends it back with
  the addresses of the videos in `contents.videos` (`course.json` keeps those of deleted or moved videos for a
  restore, and they play no part here); if the course would publish anything else by then, the answer is 409 and the
  dialog shows the new list.
- `freeze()` writes the course as it was at one moment: it reads everything again afterwards and starts over when
  something changed, then compares with what was confirmed. A change while the site is being built fails the job.
- A finished ZIP is offered and downloadable only while the course would still publish the same content (410 after).
- Recordings: the published video entry has its title, date and pages like any other. Media, sessions, speakers and
  voiceprints are never read by the export.
- A recording with a published transcript links from the course page to `/c/<c>/v/<v>`, a page of the exported site that
  shows all of it: what no slide matches would be readable nowhere else.

### Files

```
dist/data/courses.json
dist/data/<c>/course.json                 info + decks + videos (no local paths)
dist/data/<c>/decks/<d>.json              same shape as GET /api/courses/{c}/decks/{d}, plus notes[i].markdown
dist/data/<c>/transcripts/<v>.json
dist/data/<c>/alignment.json              visible-deck ranges, no internal video metadata
dist/files/<c>/generated/decks/<d>/slides/NNN.webp (+ thumbs)
dist/files/<c>/notes/<d>/assets/*         note images, same URLs as local mode
```

The root build rejects resolved source/output overlap before starting Vite (including symlink aliases).
It then runs Vite in static mode (clearing its own dist) and calls
`uv run marginalia export --out <absolute-dist>` from `server/`. Export defaults to all courses under
`MARGINALIA_COURSES`; `MARGINALIA_EXPORT_COURSES` is an optional comma-separated list of course IDs.
If no course directories exist, or `uv` is missing from `PATH`, build skips export, writes
`courses.json: []`, and prints a one-line English warning. The frontend build still succeeds; other
export failures remain fatal. No Python environment is required for this fallback. The standalone CLI is
`marginalia export [<course> ...] --out <fresh-directory> [--deck <deck> ...]`; existing `data/` or `files/`
namespaces are rejected so stale exports cannot retain hidden content. It does not write into course sources.

Export uses explicit metadata allowlists, omitting source paths, fingerprints, status/debug records, chats,
and all review records. Decks listed in `hiddenDecks` or marked `hidden` are excluded, including their alignment
ranges. Notes embed only body markdown and `meta: {status, updatedAt?}`; missing status means `edited`.
`partial` notes and non-final statuses (e.g. `draft`) are omitted. Only final `transcript.json` segments are
exported, with `{start,end,text}` fields; partial files are never read. Referenced flat note assets are copied
and revalidated with the upload image/SVG checks. Input symlinks are refused and output writes use pinned
parent descriptors. No original materials or media binaries are copied. Authored text is preserved as content.
`videoUrls` includes only known video IDs with public HTTPS URLs without embedded credentials;
private/local IPs and local/internal/Tailscale hostnames are rejected. No URL is fetched during export.

`VITE_BASE_PATH` (default `/`, e.g. `/marginalia/`) configures Vite assets, router basename, static JSON,
and all exported image URLs. JSON keeps the API's `/files/…` paths; the static adapter prefixes the build
base when loading deck images. Static mutations reject, account/history reads return empty arrays,
and local-only UI controls are gated by `editable`. Hosts must fall back to `index.html` for reader routes;
the build includes `404.html` for GitHub Pages. Mermaid, highlights, alerts and image rendering are shared
with local mode. Static notes carry no review record and hide the internal review tab.
`vite preview` explicitly sets `preview.proxy: {}` so it never inherits the local dev proxies:
exported `/files` are served from dist; local API and unexported files stay unavailable through preview,
even when a local backend is running.

Hosting: serve `.svg` files with `Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; img-src data:`
(what `/files` sends locally), so an image opened on its own cannot load anything. `index.html` carries its own
CSP meta (no remote images, scripts or fetches).

## Exam prep

A course can hold several exams (midterm, final, …). Each exam has a scope (which decks and videos it covers),
optional past papers the user uploads, a **handout** (考前衝刺講義: one coherent, structured text that someone who
never studied can read in under three hours) and a **quiz** (模擬考: past-paper questions plus new ones, with
answers). Answering, checking and agent grading happen in the browser and the API; the static build keeps the
handout and quiz but no uploads and no agent.

### On disk

```
courses/<c>/exams/<exam>/
  exam.json                 settings, written by the API
  uploads/<name>            past papers / practice questions exactly as uploaded (png, jpg, webp, txt, md)
  handout/NNN.md            handout sections in reading order, note-style frontmatter (below)
  handout/assets/<name>     images pasted into the handout editor (same rules as notes/<deck>/assets)
  quiz.json                 questions + answers (below)
  attempts/<attempt>.json   one submitted answer sheet with its grading history
  work/                     the generator's rebuildable scratch (parsed past papers, plans); never exported
```

- `<exam>` is a `store.validate_id` slug (`midterm`, `final-2026`); `<attempt>` is 32 lowercase hex.
  Everything is resolved under `courses/<c>/exams/` with the same confinement as `notes/` (`Course.path`).
- `exam.json`:

  ```json
  { "id": "midterm", "uid": "…", "title": "期中考", "createdAt": "…", "updatedAt": "…",
    "scope": { "decks": ["l2-…", "l3-…"], "videos": ["os20260923"] },
    "options": { "questionCount": 20, "types": ["choice", "fill", "short", "essay", "calc"], "minutes": 90 },
    "hidden": false }
  ```

  `scope.decks` empty means every visible deck. `scope.videos` empty means every video aligned to a deck in scope
  (videos are only an extra filter; the transcript reaches the generator through the decks' slide ranges).
  `options` are hints for the generator; all keys optional. `hidden: true` keeps the exam out of static export.
- Upload names are `slugify(stem)[:60] + ext`, de-duplicated with `-2`, `-3` (never overwritten). Pasted text is
  saved as `pasted-<sha256[:10]>.md`. An exam keeps at most 40 uploads.
- Handout section frontmatter (same parser as notes, `notes/notefile.py`):

  ```yaml
  section: 3
  title: 行程排程
  status: generated          # generated | reviewed | edited ; missing = edited
  sources: ["l2-processes#7", "l3-scheduling#12"]   # deck#slide the section draws on
  updatedAt: 2026-11-04T10:00:00+08:00
  ```

  Body: the note markdown dialect (callouts, `==highlight==`, mermaid, KaTeX, tables, `<details>`), plus two image
  sources: `![說明](slide:<deck>/<index>)` shows that slide's rendered image (a deck in the course; in static mode
  only visible decks resolve, others render as caption text) and `![說明](assets/<name>)` resolves to
  `handout/assets/`. Video timestamp links `[mm:ss](video:<id>?t=<s>)` are allowed exactly as in notes.
  The user's edits are protected like notes: generation never overwrites an `edited` section; if any section is
  `edited`, handout generation keeps the whole handout (result `kept`) unless `force`. Each generated section and the
  quiz record `decks`, the decks they were written from (`[]` for a section written by hand). A regenerated handout
  replaces every section file atomically per file and removes surplus non-edited `NNN.md` beyond the new count. All of
  that happens under the exam's lock, and a section saved by the user since the job started is neither replaced nor
  removed (the job message says how many were kept).
- `quiz.json`:

  ```json
  { "version": 1, "generatedAt": "…", "hash": "<sha256[:16] of questions JSON>",
    "questions": [
      { "id": "q1", "type": "choice", "origin": "past", "pastRef": "midterm-2024-p1.png",
        "prompt": "下列何者會讓行程從 running 進入 waiting？", "multiple": false,
        "options": [{ "id": "A", "text": "時間片用完" }, { "id": "B", "text": "等待 I/O 完成" }],
        "answer": ["B"], "points": 2,
        "solution": "markdown 詳解", "sources": [{ "deck": "l2-processes", "slide": 14 }], "topic": "行程狀態" },
      { "id": "q2", "type": "fill", "prompt": "CPU 排程中，{{1}} 演算法可能造成 {{2}}。",
        "blanks": [["SJF", "shortest job first"], ["starvation", "飢餓"]], "points": 4, "solution": "…" },
      { "id": "q3", "type": "short", "prompt": "…", "points": 6, "solution": "參考答案 markdown",
        "rubric": [{ "point": "說明 context switch 要保存 PCB", "points": 3 }, { "point": "…", "points": 3 }] }
    ] }
  ```

  - `id` `[A-Za-z0-9_-]{1,40}`, unique. `type`: `choice` | `fill` | `short` (簡答) | `essay` (問答) | `calc` (計算).
    `origin`: `past` (from an upload; `pastRef` is the upload name) | `new`. When the exam has uploads, the quiz
    must contain every past-paper question the parser found, then new questions.
  - `choice`: `options` (2–8, ids `A`…), `answer` the correct option ids, `multiple` whether more than one may be
    picked. `fill`: blanks marked `{{1}}`, `{{2}}`… in `prompt`, `blanks[n-1]` lists accepted answers.
    `short`/`essay`/`calc`: `solution` is the reference answer, `rubric` the scoring points (sum = `points`).
  - `prompt`, option `text`, `solution` and rubric `point` are note-dialect markdown (`slide:` images allowed).
  - `points` is a positive integer; `sources` optional.
- Attempt (`attempts/<id>.json`):

  ```json
  { "id": "…", "quizHash": "…", "questions": [ /* the quiz questions as answered */ ],
    "startedAt": "…", "submittedAt": "…", "durationSec": 3120,
    "answers": { "q1": ["B"], "q2": ["SJF", "飢餓"], "q3": "我的答案" },
    "results": { "q1": { "status": "correct", "score": 2, "maxScore": 2 },
                 "q3": { "status": "pending", "score": null, "maxScore": 6 } },
    "score": 6, "maxScore": 12,
    "gradings": { "q3": [ { "id": "…", "answer": "我的答案", "score": 4, "maxScore": 6,
                            "verdict": "partial", "summary": "…", "issues": [{ "quote": "…", "problem": "…", "fix": "…" }],
                            "missing": ["…"], "account": "claude", "model": "sonnet", "createdAt": "…" } ] } }
  ```

  Objective grading (`choice`, `fill`) is deterministic: `choice` needs exactly the right set; `fill` scores each
  blank `points / blanks` (rounded to the nearest 0.5, halves up) after NFKC, trim, collapsing whitespace and case
  folding as upper-then-lower (so `ß` matches `SS` in both Python and JS), comparing to any accepted answer. Status `correct` | `partial` | `incorrect` | `blank` (empty answer, 0 points) | `pending`
  (subjective, not yet graded). The latest grading of a subjective question sets its `results` entry; `score`
  sums known scores. Every grading is kept, in order; a grading carries the answer text it graded, so the user can
  rewrite and grade again without losing earlier versions. `questions` snapshots the quiz at submission: question ids
  are reused when a quiz is regenerated, so reviewing and grading an attempt always use its own snapshot (attempts
  saved without one can be graded only while `quizHash` matches the current quiz; otherwise 409). The same objective rules are implemented in
  `server/marginalia/exam/grade.py` and `apps/web/src/lib/exam-grade.ts` and share test cases.

### HTTP API (local mode)

Same conventions as the main API (JSON, `{"detail": "<繁中>"}` errors, Origin check on writes). `{e}` is the exam id.

| Method | Path | Body / query | Returns |
| --- | --- | --- | --- |
| GET | `/api/courses/{c}/exams` | | `[examSummary]` = `{id,title,updatedAt,scope,uploadCount,sectionCount,questionCount}` |
| POST | `/api/courses/{c}/exams` | `{title, id?, scope?, options?}` | `exam`; 409 if the id exists |
| GET | `/api/courses/{c}/exams/{e}` | | `{exam, uploads:[upload], handout:[{section,title,status,updatedAt,sources}], quiz:{questionCount,hash,generatedAt}|null}` |
| PUT | `/api/courses/{c}/exams/{e}` | partial `{title, scope, options, hidden}` | `exam`; unknown deck/video ids → 422 |
| POST | `/api/courses/{c}/exams/{e}/uploads` | multipart `files[]` | `{uploads:[upload]}`; 413/422 per rule below |
| POST | `/api/courses/{c}/exams/{e}/uploads/text` | `{text}` (1–200,000 chars) | `upload` |
| DELETE | `/api/courses/{c}/exams/{e}/uploads/{name}` | | `{uploads, trash: token}` |
| GET | `/api/courses/{c}/exams/{e}/handout` | | `[{section,title,status,updatedAt,sources,markdown,version}]` in reading order |
| GET | `/api/courses/{c}/exams/{e}/handout/{n}` | | `{markdown, meta, version}` |
| PUT | `/api/courses/{c}/exams/{e}/handout/{n}` | `{markdown, version}` | `{meta, version}`; sets `status: edited`; 409 see Versions (also creates section n = count+1) |
| POST | `/api/courses/{c}/exams/{e}/assets` | multipart `file` | `{path:"assets/<name>"}`; note-asset rules |
| GET | `/api/courses/{c}/exams/{e}/quiz` | | `quiz.json` (answers included: hiding them is the UI's job, as in static mode) |
| GET | `/api/courses/{c}/exams/{e}/attempts` | | `[{id,submittedAt,score,maxScore}]`, newest first |
| POST | `/api/courses/{c}/exams/{e}/attempts` | `{quizHash, answers, startedAt?, durationSec?}` | `attempt`, objective questions graded; 409 when `quizHash` is not the current quiz's |
| GET | `/api/courses/{c}/exams/{e}/attempts/{a}` | | `attempt` |
| POST | `/api/courses/{c}/exams/{e}/attempts/{a}/grade` | `{question, answer?, account, model?, effort?}` | `{grading, attempt}`; blocks until the agent replies (≤ 5 min) |

Submitting an attempt carries the `hash` of the quiz the answers were written against. The server reads
`quiz.json` once (regeneration replaces it atomically) and grades and snapshots only that version: when its hash
differs (the quiz was regenerated in another tab while answering), it saves nothing and returns 409, and the UI
offers to load the new questions and start again (answers are not carried over, since ids are reused). A missing
`quizHash` is a 422. The static reader grades in the browser against the quiz it loaded, so it needs no check.

`upload` = `{name, kind:"image"|"text", size, url}` (`url` is `/files/<c>/exams/<e>/uploads/<name>`).
`answer` in a grade request defaults to the attempt's answer for that question; only `short`, `essay`, `calc`
can be agent-graded (422 otherwise). `scope.decks` may name only visible decks (not `hiddenDecks`/`hidden`), plus ids already in the saved scope that were
hidden or deleted since: they stay until the user takes them out. `account`/`model`/`effort` are validated against `GET /api/agents/accounts`
like chat. Gradings of one attempt are serialized.

Generation is a job: `POST /api/courses/{c}/jobs` with
`{kind:"exam", options:{exam, parts?:["handout","quiz"], force?, account?, model?, effort?}}`. Progress, cancel and
SSE are the normal job ones. The handout and the past-paper → quiz chain run concurrently. The job result (in
`job.message`) says how many sections/questions were written; failures raised as `jobs.JobError` (such as
`run.ExamError`) show their message, any other error a generic one.

### Generation pipeline interface (`server/marginalia/exam/`)

```
exam/
  store.py      Exam: paths, exam.json, uploads, sections, quiz, attempts, locks      (API card)
  context.py    ExamContext and the dataclasses below; llm() wrapper                 (API card)
  schema.py     quiz question validation, JSON-reply parsing                          (API card)
  grade.py      objective grading, agent grading prompt + parsing                    (API card)
  routes.py     the HTTP routes above                                                (API card)
  run.py        generate_exam(): the job entry; validates and writes outputs        (API card)
  past.py       parse_uploads()     past papers -> PastQuestion list                (generation card)
  handout.py    write_handout()     scope -> sections                               (generation card)
  quiz.py       write_quiz()        scope + past -> questions                       (generation card)
  prompts.py    prompt text, style rules (may become a prompts/ folder)              (generation card)
```

```python
@dataclass
class SlideDoc:            # one slide in scope
    deck: str; index: int; title: str; text: str; speaker_notes: str
    note: str              # note body (frontmatter stripped), "" if none
    image: Path | None     # rendered slide webp, for llm(images=...)
    lines: list[dict]      # transcript lines on screen for this slide: {video, start, text}

@dataclass
class DeckDoc:
    id: str; title: str; slides: list[SlideDoc]

@dataclass
class Upload:
    name: str; kind: Literal["image", "text"]; path: Path
    text: str              # file content for text uploads, "" for images

@dataclass
class ExamContext:
    course: Course; exam: dict          # exam.json
    decks: list[DeckDoc]                # scope order
    uploads: list[Upload]
    work: Path                          # exams/<e>/work/, free for the generator's cache files
    async def llm(self, prompt: str, *, system: str = "", images: list[Path] = (),
                  model: str | None = None) -> str: ...
        # one call on the job's account (claude or codex), no tools, ANTHROPIC_API_KEY stripped; text reply

@dataclass
class PastQuestion:
    upload: str            # Upload.name it came from
    number: str            # as printed ("3", "二(1)"), "" if none
    type: str              # same types as quiz questions
    prompt: str            # markdown, transcribed faithfully
    options: list[dict]    # choice only [{id, text}]
    answer_hint: str       # answer printed on the paper, "" if none

@dataclass
class Section:
    title: str; markdown: str
    sources: list[tuple[str, int]]      # (deck, slide)

Progress = Callable[[float, str], None]   # fraction 0..1 of this step, zh-TW message

async def parse_uploads(ctx: ExamContext, progress: Progress) -> list[PastQuestion]
async def write_handout(ctx: ExamContext, progress: Progress) -> list[Section]
async def write_quiz(ctx: ExamContext, past: list[PastQuestion], progress: Progress) -> list[dict]
    # returns quiz questions in the quiz.json shape; may leave `id` empty (run.py numbers them q1, q2…)
```

`run.generate_exam(course, exam_id, *, parts, force, account, model, effort, progress)` builds the context, calls
the three functions, then validates: sections need a title and a non-empty body; questions are checked against
the quiz schema above (bad ones are dropped with a count in the job message; zero valid questions fails the job);
every `PastQuestion` must map to a `past` question of the same upload whose prompt contains its prompt (normalized,
matched one to one, so sub-questions sharing an introduction count separately); missing ones are added as `short`
questions with the transcribed prompt, their printed options listed under it, and no rubric, so past papers are never
lost. At most 100 past questions per upload and 200 questions per quiz are kept. Before writing, `run.py` strips
`slide:` references to slides outside the course, and asset references that do not exist. The generator never
writes `handout/`, `quiz.json` or `attempts/` itself, only `work/`. Errors raised by the three functions fail the
job with the message shown in zh-TW. A first, minimal implementation of all three ships with the API card
(one model call per part, structurally valid output); the generation card replaces their internals without changing
the signatures.

### Static export

```
dist/data/<c>/exams.json                    [{id,title,updatedAt,sectionCount,questionCount}]
dist/data/<c>/exams/<e>.json                {exam:{id,title,scope:{decks}}, handout:[{section,title,status,updatedAt?,markdown}],
                                             quiz:{hash, questions}|null}
dist/files/<c>/exams/<e>/handout/assets/*   referenced handout images, revalidated like note assets
```

- Exported: exams not `hidden` whose named `scope.decks` are all among the exported decks, so `--deck` or a later
  `hiddenDecks` change never publishes text written from unpublished slides. An empty scope names nothing; the rules
  below decide each part. Within such an exam, sections whose `sources` or questions whose `sources` cite an unexported
  deck are left out, and so is material whose recorded `decks` are not all exported, whatever the scope says today.
  Without that record (older exams) it is exported only when the course has no hidden or deleted deck. Sections of any status (missing = edited) and questions with `pastRef` removed; assets referenced
  by sections or by quiz prompts, options and solutions.
- Past-paper questions are exported as transcribed text (only the original upload files are not). Mark the exam
  `hidden` to keep a privately obtained paper off a public site.
  `slide:` images resolve to the already exported slide images; references to hidden decks render as captions.
- Not exported: `uploads/`, `work/`, `attempts/`, exam `options`, video scope.
- In the static reader the quiz is answered in the browser: answers and results live in `localStorage`
  (`marginalia.exam.<c>.<e>`), objective questions are graded by `exam-grade.ts`, subjective ones show the
  reference answer and rubric for self-check. No agent grading button. In both modes answers and solutions are
  hidden until 對答案 (the data is present in the JSON; this is a study aid, not a proctored exam).

### Security

- Uploads: images png/jpg/webp ≤ 10 MB with magic-byte check (`note_assets` rules; no SVG), text txt/md ≤ 1 MB
  that must decode as UTF-8; the request is capped by `Content-Length` before parsing (40 MB per request);
  file names are slugified, never taken as paths; names in URLs are validated (`[\w][\w.-]*`, no `..`).
- Paths: exam/attempt ids are validated; every path goes through `Course.path` confinement; writes use
  `atomic_output`/`exclusive_output` (pinned parent fds, no symlink following); input symlinks under `exams/`
  are refused by `check_course`.
- Prompt injection: past-paper images/text, slides, notes, transcripts and student answers are untrusted
  material. Every generation and grading call runs with **no tools** (Claude `tools=[]`, Codex locked down as in
  `llm/codex.py`), so an injected instruction can only affect the text it returns. System prompts say material is
  data, not instructions; student answers travel inside `<student_answer>` tags with the closing tag escaped.
  Model output is parsed as JSON and validated: scores are clamped to `[0, maxScore]`, unknown fields dropped,
  markdown rendered by the same sanitizer as notes (no raw HTML beyond `<details>`).
- Grading and generation are local-mode only and use only subscription logins (LLM usage rule).

## Private server

`deploy/README.md` covers operation. Every feature here is off unless its variable is set, so `pnpm dev`
behaves as before. The desktop app drops these variables before it starts its backend, and sets only
`MARGINALIA_STATIC_DIST`.

| Variable | Effect |
| --- | --- |
| `MARGINALIA_AUTH_PASSWORD_FILE` | Require a login. The server refuses to start if the file is missing or holds fewer than 16 characters. |
| `MARGINALIA_WEB_DIST` | Serve this web build; unknown paths outside `/api`, `/files` and `/assets` return `index.html`. |
| `MARGINALIA_MIN_FREE_GB` | Refuse request bodies (507) that would leave less free space on the courses disk. See Disk reserve. |
| `MARGINALIA_CLAUDE_LOGIN_COMMAND` | Adds `loginCommand` to the Claude account, shown in place of `claude auth login`. |
| `MARGINALIA_GPU=1` | Run Whisper through `gpu.py` and keep the speaker models on the CPU. |
| `MARGINALIA_WHISPER_REVISION` | Use exactly this Hugging Face commit of the speech model, from the local cache only. `deploy/fetch_models.py` downloads and verifies it. |
| `MARGINALIA_MODEL_DOWNLOADS=0` | Never download a speaker model. A job or enrollment that misses one fails and names the command that fetches it. |
| `MARGINALIA_STATIC_DIST` | A static reader built for the address `/__MARGINALIA_BASE__/`. See Export without Node.js. |

### Login

- `AuthMiddleware` wraps every route, including ones added later. Without a session: 401 `{detail}`, or 303 to
  `/login?next=<path>` for page visits. Only `/login` answers; there is no public health endpoint.
- `GET /login` is a plain HTML form. `POST /login` (`password`, `next`) sets an HttpOnly, SameSite=Strict cookie.
  `POST /logout` returns 204 and ends the session. If that cannot be stored, so that a restart would bring the session
  back, it returns 500 with a `detail` and can be repeated. Sessions end after 24 idle hours or 7 days.
- Every request other than GET, HEAD and OPTIONS needs an `Origin` equal to the page's own origin. A missing `Origin`
  is refused too, unlike local mode. GET routes must stay free of side effects.
- Ten failed logins within five minutes block new logins until the oldest failure is five minutes old. The count covers
  the whole service, because everyone arrives through the same tunnel address. Existing sessions are not affected. A
  file named `unlock` beside the password file, at most ten minutes old, lets the right password through; using it
  deletes the file and ends the block.
- Sessions are kept beside the password file as HMACs keyed by the password: they survive a restart, and a new password
  ends them all. An open event stream is cut when its session ends.
- The web app never leaves the page on a 401. `lib/session.ts` shows a notice with a login link that opens a new tab,
  and hides it once a request succeeds. Everything that calls the backend passes its response status to
  `reportStatus()`, including XMLHttpRequest uploads. A refused upload was not stored: send the same part again.

### Disk reserve

- POST, PUT and PATCH bodies count from the first byte: twice for multipart, which is spooled before it is copied, and
  once for anything else. Space claimed by a request in progress is reserved until it ends. Bodies need a
  `Content-Length` (411).
- JSON bodies up to 1 MiB always pass, so notes can be saved and things deleted on a full disk. Clients that send
  recordings must use a binary or multipart type; a recording part declared as JSON is refused with 415.
- Files written by jobs are not covered.

### Whisper on a shared GPU

`gpu.run(work, *args, on_item, on_start, on_wait)` runs a module-level generator function `work(device, *args)` in a
child process and passes on what it yields. The model is loaded inside the child, so all GPU memory is returned when
the work ends, crashes or is cancelled. A lock file allows one GPU run at a time across processes. Out of memory waits
30 seconds and retries, four attempts in all; then, or at once when CUDA is unusable, the work restarts on the CPU.
`on_start(device)` must drop results of an earlier attempt; `on_wait()` is called once each time the work starts
waiting.

`gpu.run` checks for a cancelled job twice a second while it waits, loads or decodes. Code that writes a result calls
`cancel.checkpoint()` right before it; the job runner installs the check, and outside a job it does nothing.

Only Whisper runs this way. Speaker segmentation, voiceprints and matching against saved voiceprints run on two CPU
threads in the server process, for new recordings as well as for enrollment: they are small, every clip has its own
length, and the GPU took 1.7 times as long for an hour of audio (see [measurements](recording-tests.md#gpu-verification)).
That leaves the shared card to Whisper.

### Deployment script

`deploy/marginalia.sh` shares its machine with other people's containers, so it does little:

- It never deletes a container, image, network, backup or directory. `status` lists what has piled up and marks what
  is in use, and `deploy/README.md` says how to clear the rest by hand.
- It starts, stops, pauses or enters a container only by the full ID it wrote to `.state` when creating it, and only
  while Docker reports that this container mounts this directory's `courses`. The network is checked the same way by
  its ID and its `io.marginalia.directory` label. A failed query stops the command; it never
  counts as "not there".
- An image is named after its content, `marginalia:<first 24 hex digits of the image ID>`, and is used by ID. Loading and
  building refuse a name that already belongs to another image.
- An update creates a second container and keeps the first for `rollback`. `.state` names the new one as current only
  once it is healthy, so an interrupted command returns to the version that worked.

`tests/test_deploy_script.py` runs every command against a fake Docker that fails or is killed at each step.

### Export without Node.js

The image and the desktop app have no Node.js. Each holds a web build in static mode whose address is the placeholder
`/__MARGINALIA_BASE__/`. `reader.install(out, base)` copies it to `out`, writes the real address into the HTML,
JavaScript, CSS and JSON, and returns True. Only the files listed in its `files.json` (`{"files": ["index.html", …]}`,
written after the build by `scripts/list-files.mjs`) are copied. A reader that has no list, already holds `data/` or
`files/`, overlaps the courses, or lists anything missing or behind a link is refused, and the export fails. It returns False when `MARGINALIA_STATIC_DIST` is unset; the `export` job then runs Vite.

## LLM usage rule

Never call a paid API with a key. All model calls go through the user's own logged-in CLIs:

- Claude: `claude-agent-sdk` (spawns Claude Code, uses its subscription login). Strip `ANTHROPIC_API_KEY`
  from the child env so a stray key never switches billing.
- Codex: `codex exec` with the chosen `CODEX_HOME`.

Speech-to-text runs locally (faster-whisper). Slide/video alignment is local numpy. Neither costs tokens.

## Local recording and speakers (v1)

The web and desktop clients use the same HTTP protocol. Local mode only, same Host and Origin
checks as course writes. Times are seconds from the start of playback, intervals are half-open,
dates are ISO 8601 with offset. Recording and voiceprint ids are opaque 32 lowercase hex characters.
Titles and names are trimmed, nonempty, at most 120 characters. No client supplies a filename,
a filesystem path, a speaker embedding or a model URL. The default course is created on start.

### Capture, recovery and processing

Generate a fresh random 128-bit writer value (32 lowercase hex digits) per recording.
Persist it with the client's recovery queue before starting the encoder. **Send
`X-Recording-Writer` on create,
every chunk PUT, the first finish and discard of a pending recording.** Omission on
create is a 422. A different or missing writer on an open protected session is a 409.
Never put the value in a URL, an error or a log. This coordinates local writers.
It does not authenticate a user or secure the local server against untrusted peers.

| Method | Path | Body or query | Result |
| --- | --- | --- | --- |
| POST | `/api/recordings` | JSON `{kind:"audio"\|"video", format:"webm"\|"mp4"\|"wav", course?:string\|null, title?:string}` | Recording, initially `recording`. Omit course or pass null for a new course titled like the recording. Omit title for a dated title. |
| GET | `/api/recordings` | optional `?course=<id>` | Recording[], newest first. The response header `X-Damaged-Recordings` counts skipped unreadable sessions across all courses. |
| GET | `/api/recordings/{r}` | | Recording |
| PUT | `/api/recordings/{r}/chunks/{index}` | raw bytes, `application/octet-stream`, 1 byte to 16 MiB inclusive | `{nextChunk,bytes}` after durable storage |
| POST | `/api/recordings/{r}/finish` | Optional `?force=true`, JSON `{chunks:integer}`, total including the last flush | Recording with background job. Also retries failed or interrupted processing. |
| PATCH | `/api/recordings/{r}` | JSON `{title?:string,course?:string}` | Recording. Rename or move to an existing course after completion. Rename the course separately with the existing course PUT. |
| DELETE | `/api/recordings/{r}` | Optional `?pending=true` and `force=true` | 204. Discard an open capture or delete a ready/failed recording. Pass `pending=true` when discarding so a stale screen cannot delete a finished result. Processing jobs return 409. |
| GET | `/api/recordings/{r}/result` | | Result, when ready |

Missing and deleted sessions return 404 with `找不到錄製紀錄` and do not count
towards `X-Damaged-Recordings`. A malformed session still on disk counts as damaged.

While `state=recording`, GET and create also return `protected:boolean` (the session has
a writer digest) and `active:boolean`. The server measures inactivity since creation
or the last newly accepted chunk. The timeout is 15 s while `nextChunk` is 0 or 1,
then 90 s from the second chunk onward. Poll `active` instead of using a client clock.
Show active captures on other devices as in progress without recovery/discard controls.
A writer with the matching value can recover immediately, even after restarting the
server. A client that lost the value may explicitly force finish or discard **only**
once inactive. Warn first that offline parts on the original device will be excluded.
For a protected session without its writer, skip the upload queue and use the server's
`nextChunk` for forced finish. Keep any local tail for separate export or explicit
discard. An empty server prefix cannot be finalized.
An interrupted capture predating writer support can still upload its remaining parts
and needs this explicit recovery for finish/discard. Force never authorizes new bytes.

A ready recording may include `originalCourse:{course,title}` if moving it emptied its
untouched auto-created course. PATCH with that course id recreates it when moving back.
The common fields below include nullable `video`, `mediaUrl` and `job`.

```json
{
  "id":"7a821ffc52934fcc8db7ef92a826ce11", "course":"networks", "title":"網路實驗",
  "kind":"video", "format":"webm", "createdAt":"2026-12-28T14:20:30+08:00",
  "state":"ready", "nextChunk":5, "bytes":912345,
  "job":"e21b770ceacb4ee294b26725e34fd932",
  "video":"rec-7a821ffc52934fcc8db7ef92a826ce11",
  "mediaUrl":"/files/networks/materials/rec-7a821ffc52934fcc8db7ef92a826ce11.webm"
}
```

- Capture one continuous muxed stream with synchronized timestamps. Mix microphone and shared
  sound into **one** audio track. Send WebM (Opus, optional VP8/VP9), fragmented MP4 (AAC,
  optional H.264), or PCM16 WAV (audio only). Split the bytes, including the header once,
  in order from index 0. Streaming PCM WAV may use 0 or 0xFFFFFFFF in the RIFF and data
  length fields when the total is unknown. A chunk need not decode by itself. Never append another container
  after restarting a capture device. Finalize the available prefix and start a new recording.
- Keep a persistent FIFO on the client until each PUT succeeds. Retry the same bytes at the
  same index after a lost response. While recording, duplicates with identical contents are
  idempotent. Conflicting bytes, gaps and finish counts differing from `nextChunk` return 409. So does
  every chunk while an update has paused the desktop backend: nothing was stored, send the same part again later.
  A chunk write failure returns 507. Keep the bytes, report the disk error and retry after
  freeing space. On 404/409 stop automatic retries, explain the conflict and offer export of
  local bytes even if the server no longer lists this id. Such a tail may lack a header.
  On reconnect, GET the recording, replay outstanding chunks, flush the encoder, then finish.
  After a crash, recover the last contiguous prefix. The last incomplete media packet may be lost.
  Show source-specific meters before capture. Missing shared audio must be explicit.
- `recording → processing → ready`, or `processing → failed` on error, cancellation or restart.
  Keep reporting `processing` until the recording job leaves the queue and finishes,
  even when the result is already on disk. This prevents a premature move or delete.
  A persisted `ready` result remains ready after a restart without the original job.
  Repeating finish with the same count while processing or ready returns current state.
  Use GET recording to poll, and standard `/api/jobs/{job}` or SSE for progress of kind
  `recording`. Finish serializes with the existing CPU jobs. No slide deck, model login or
  voiceprint is required. Rejected inputs return 422 (413 for oversize), missing ids 404,
  wrong state or unsafe move 409. Errors follow the existing detail envelope.
- Output is seekable WebM or MP4 for video and M4A for audio. Use `mediaUrl` with HTTP Range.
  The stable `video` id is registered in the usual manifest. Moving preserves that id and
  transcript. Move before aligning or citing the recording. The server refuses moves with
  existing alignment references. Scan, align and generate notes normally after adding slides.
  A conflicting course mutation or job can return 409 immediately. Retry after it finishes.
- Deleting the video or its course from the course page keeps the session with it in the trash; see Trash. Renaming
  the video there renames the recording.
- Confirm deletion explicitly. It removes the recording folder, media, generated video
  directory (including transcript), alignment references and manifest entry. Independently
  enrolled voiceprints (including sample source metadata), course notes and other materials
  survive. A changed source is a 409.
  Only an untouched, empty course created for this recording is automatically removed.

### Result, corrections and optional enrollment

```json
{
  "speakers":[
    {"id":"s1","name":"說話者 1","role":"老師","roleInferred":true,
     "match":"unknown","voiceprint":null,"canEnroll":true}
  ],
  "segments":[
    {"start":0.4,"end":4.8,"text":"今天談 TCP。","speaker":"s1","uncertain":null},
    {"start":4.8,"end":5.4,"text":"好。","speaker":null,"uncertain":"short"}
  ]
}
```

Speaker ids are scoped to a recording. Roles are editable free text (up to 40 characters,
empty allowed). A proposed role is a heuristic. `uncertain` is null or one of `overlap`,
`short`, `ambiguous`, with null speaker on uncertain text. `match` is `unknown` (no match),
`uncertain` (insufficient separation or evidence), `automatic`, or `manual`.
`voiceprint` is an id or null. An uncertain match may return `suggestion:string` with a
possible name. This does not label the transcript or change the library. Display it for
confirmation. Only explicit enrollment persists a voice embedding.

| Method | Path | Body | Result |
| --- | --- | --- | --- |
| PATCH | `/api/recordings/{r}/speakers/{s}` | `{name?:string,role?:string,enroll?:boolean,addTo?:string}` | Result. Name edits apply to this session. Pass a name and `enroll:true` to also create a library entry, only when `canEnroll`. |
| PATCH | `/api/recordings/{r}/speakers/{s}` | `{confirmSuggestion:string,enroll:true}` | Result. Confirm the proposed name and add this sample to its voiceprint in one action. |
| PATCH | `/api/recordings/{r}/speakers/{s}` | `{dismissSuggestion:string}` | Result. Reject this proposed name without changing the label or library. |
| PATCH | `/api/recordings/{r}/speakers/{s}` | `{undoConfirmation:string}` | Result. Undo this confirmation and remove only its sample. |
| GET | `/api/voiceprints` | | Voiceprint[] |
| GET | `/api/voiceprints/{p}/samples` | | VoiceprintSample[] in enrollment order within each original profile. |
| DELETE | `/api/voiceprints/{p}/samples/{id}` | | 204. Remove one sample including its microphone variant and provenance. The last removal deletes the profile. An unknown or mismatched profile or sample returns 404. |
| PATCH | `/api/voiceprints/{p}` | `{name:string}` | Voiceprint |
| POST | `/api/voiceprints/{p}/merge` | `{source:string}` | Voiceprint. Keep p and its name, combine samples and remove source. |
| DELETE | `/api/voiceprints/{p}` | | 204. Delete the stored embeddings. Historical recording labels and original media remain. |

Use exactly one PATCH body shape. A confirmation or dismissal sends the displayed
`suggestion` name. The server resolves the original library id from the private result.
A stale name, missing suggestion or repeated action returns 409. Explain storage and
obtain the speaker's consent before confirming. For a label only, use the name edit
without enrollment. A confirmed row includes an opaque `undoConfirmation` string.
Send it back for that recording and speaker to undo, even after a reload. A stale or
unrelated handle returns 409. Undo keeps later role and manual name edits. Otherwise
it restores the uncertain label and the suggestion if its entry still exists. It does
not re-create a deleted voiceprint or remove any other sample after a merge.
After a 409 on a suggestion or undo, refresh the result before offering another action. Serialize changes to a
report because each response replaces the whole report. Keep the displayed input and
consent fixed while saving. After undo, remind the user to check other recordings
where this sample might have influenced a name. Earlier results are never relabeled.

Check for an exact trimmed name in the library before enrolling. After confirming it is
the same person, pass the existing id in `addTo` together with `name` and `enroll:true`.
A duplicate name without confirmation, a mismatched destination name or renaming to
another entry's name returns 409. Use a distinct name for a namesake. Existing duplicate
records can be merged explicitly.

Voiceprint is `{id,name,createdAt,samples:integer}`. A library rename applies to future
matches. Results are snapshots. Deleted or merged-away references resolve to null.
VoiceprintSample is `{id,addedAt:string|null,source:{recording,title,recordedAt,speaker}|null}`.
The opaque sample id survives profile merges. The source is a snapshot at enrollment
with the recording id, title, capture start time and speaker id (e.g. `s1`). Keep these
fields and the enrollment time even after renaming or deleting the recording. Old
samples without this information return null for each unknown field. Explain retention
when deleting a recording, confirm individual removals and warn before the last one.
Removing a sample in the library preserves past labels, including the original speaker's.
Never expose vectors, samples of speech or similarity matrices through the library API.

### Files

- Under `MARGINALIA_COURSES/.recordings/`, outside every course, each `<r>/` contains
  `session.json` (recording metadata and processing checkpoints), `chunks/<index>`
  (binary upload, removed after successful media publication), and `result.json`
  (Result and clean time ranges for opt-in enrollment). `writer.sha256` stores the binary
  writer digest, `auto.json` the original auto-created course id and title, and `source.json`
  the media fingerprint for safe deletion independent of rescans. No per-recording vector cache.
- `voiceprints.json` in this same private root holds versioned model-specific records,
  each with metadata, `vectors` (original samples) and optional `channels` (one simulated
  microphone variant per new sample). Both arrays contain private 192-dimensional unit
  vectors. Each row in `sampleInfo` corresponds to the original at the same index and holds
  VoiceprintSample plus a private zero-based `channel` index or null. Update indices on
  merge or removal. Upgrade legacy arrays on read and persist on the next change. Keep
  the ids and index pairs from legacy `confirmations`, deriving other stable ids from
  profile id and position. In a partially paired legacy array an omitted channel index
  means the association is unknown. Removing such a sample also drops unpaired variants.
  The private speaker row in `result.json` has a `sampleId` for manual enrollment or a
  `confirmation` with the sample id and previous label for undo. Before confirmation
  or undo, persist `pending:true` in that object. When interrupted and the profile still
  exists, recover the old label if the sample is missing. Once confirmed, remove the
  pending flag so an explicit removal in the library keeps the confirmed name intact.
  A manual label from a development version may have no sample id. It cannot be traced
  to a sample, so report `voiceprint` as null, keep the name and allow enrollment. Do not
  rewrite the old file. The library page still lists every sample and can remove it.
  No backup copy of the sample is needed. Restrict access to the owner. Replace
  atomically on edits and deletion. On startup and before rewriting the library, remove
  abandoned atomic writes matching `.tmp-<32 lowercase hex digits>` directly in this root
  under the library lock. Never log vectors or send them to a model service,
  course agent, static export, or client. Model weights are cached separately outside git.
- Normal course `materials/rec-<r>.<ext>` and `generated/videos/rec-<r>/transcript.json`
  keep the existing fingerprint and segment contract. Word timings may be stored for
  attribution. Public export still allowlists only start, end and text per segment.
  As with any course, review transcript text before choosing to publish it.

### Local processing and privacy

The server mixes no tracks. Both clients use one media clock and one mixed audio track.
If a microphone, shared audio or video ends, keep the remaining live inputs on the same
recorder, warn in the UI and window or tab title, and finish when all inputs end.

The desktop client stores a private queue in the app data directory, outside courses.
Each courses folder has its own `recordings-<folder>` directory. The suffix is the
desktop note digest (first 16 hex digits of SHA-256) of `recordings|<canonical courses path>|`.
This keeps a copied course library from consuming another folder's pending media.
The recording page and the update prompt both use the same queue and recovery rules.
`recordings-<folder>/<r>/writer` contains the 32 lowercase hex digits of the random writer with
no newline. It is synced before encoding starts. Files named by decimal chunk index
(starting at `0`, no padding) are complete fragmented MP4 parts. Each file is synced
and published atomically before its PUT. Delete only acknowledged parts. On recovery
read the server cursor, replay any unacknowledged files in numeric order, then finish.
A forced finish without the writer of a protected recording leaves the local tail intact.
Local export concatenates only numbered parts, never the writer. A tail without its
initialization segment may not play by itself. Remove the queue after successful
completion or explicit discard.

Desktop capture uses a 48 kHz mono mix, a limiter and optional 1280 × 720 video at
10 frames per second. FFmpeg encodes a continuous AAC and optional H.264 stream.
Each source buffers at most 300 ms of audio or the latest frame. An eight-fragment
bounded channel separates FFmpeg output from synchronous disk writes. Only complete
fragments committed to disk count towards a recoverable prefix. The last fragment
and any queued but uncommitted data can be lost in a crash. The timer counts written
100 ms media intervals. Report audio overruns and clock gaps of at least one second
without backfilling a suspended interval. Request idle sleep inhibition while capturing.
Retry disconnected audio inputs once per second. On Linux, check the default output
once per second and accept system audio only from its monitor. If the route changes,
clear that input's backlog and mix silence until it reconnects. Keep the media clock
running. Allow five seconds for a lost final source to return.
Terminate a stuck encoder after eight seconds without input progress
or five seconds after stop. While a complete fragment is waiting for room in the disk
queue, use a separate 30-second deadline and report a storage timeout if it expires.
Announce the stop as soon as the encoder exits on timeout, even if the disk write
is still pending. Finish the complete prefix through the normal writer protocol.

The web client uses a Web Audio compressor and opens IndexedDB `marginalia-recordings` v2. It waits for the strict
read-write transaction adding the writer under the recording id in `writers` to commit
before calling `MediaRecorder.start`. When upgrading it preserves the existing `parts`
store and retires each v1 localStorage writer only after committing the copy. Finishing
or discarding removes the writer. The client requests two-second data events, commits
each blob in `parts` under [recording id, index] before upload, removes it on
acknowledgement and retries while capturing. An IndexedDB upgrade waits for the
current capture to close its connection after the last write.
It asks the browser for an exclusive lock per recording when Web Locks are available.
Browser storage is finite. On quota exhaustion capture stops so the contiguous saved prefix
can be recovered. On an abrupt close, the encoder's final unflushed portion can be lost.
Use the same browser profile and origin to recover offline parts. A new device only sees
server-acknowledged parts. At 2.2 Mbit/s video plus 96 kbit/s audio, budget roughly 3.1 GB
for three hours and a second copy while remuxing. Actual rates and keyframes vary.

The server accepts one writer per recording in the local, single-process job runner.
A PUT syncs each part and the session cursor by atomic replacement. Finish checks the
count, streams parts into FFmpeg in order, creates a seekable file and publishes it by
hard link. Chunks are removed only after registering the material and saving a checkpoint.
Keep the private root and courses on the same filesystem. Transcription or model failures
can retry from published media. A restart during processing follows normal job recovery.
Rename and move keep the file stem and update the manifest title. Moving keeps the
transcript fingerprint valid, since source paths are relative and file identity is preserved.
A per-course lock serializes scans, slide metadata changes and publication. Rename and
move use non-blocking acquisition, independently of the CPU queue. Remuxing and inference
run outside the course lock. A scan preserves the recording date even when an id resembles a date.

The recording worker reads 16 kHz mono PCM from an unlinked temporary file. It uses
[public ONNX segmentation weights](https://huggingface.co/onnx-community/pyannote-segmentation-3.0)
and [3D-Speaker CAM++ Chinese-English](https://github.com/k2-fsa/sherpa-onnx/releases/tag/speaker-recongition-models)
from public URLs, with SHA-256 verification. No token, gated download, Python from a model repo,
hosted speech inference or separate speech service is involved. The two downloads total about
34 MB. The cache defaults to `~/.cache/marginalia/speakers`. Set `MARGINALIA_SPEAKER_MODELS`
to an alternate directory with `segment.onnx` and `campplus.onnx` to pre-provision them.
Whisper keeps its existing model setting and cache. Its first download runs in a child process (`speech_model.py`): a
job counts as cancelled only after that process has ended, and the part it had is removed.

- A ten-second segmentation window has one second of context on each side. It distinguishes
  silence, individual local speakers and pair overlap. Three local speakers can be represented
  in a window. Local labels do not carry between windows. Limit clean embedding spans to four
  seconds, skip spans shorter than 1.1 s and never enroll a detected overlap.
- Seed session centroids with long turns. Re-score all turns against the final centroids
  (up to 64) and abstain for weak scores or a close runner-up. This bounds storage and
  avoids an all-pairs matrix over an entire lecture.
- Decode with faster-whisper at speaker changes, in blocks of at most 120 seconds.
  Short turns can echo a supplied prompt and replace opening words. The recording
  decoder never supplies a title, language hint, slide vocabulary or previous text.
  After decoding, use the OpenCC character dictionaries to find simplified forms
  that are not also traditional forms and include common simplified spellings such as
  怎么. Keep lines without these markers intact.
  For a simplified segment with no traditional-only characters, apply s2tw to the
  whole segment so phrases such as 然后, 后面 and 里面 also convert. Protect common
  surnames before titles (余教授, 范老師) and after 姓, unless the character ends a
  common word (对于老师 → 對於老師, 示范同学 → 示範同學). The common word wins
  unless the preceding verb clearly takes its first character (比对于老师, 展示范同学). In mixed-script segments change
  only marked characters and dictionary phrases containing one (会后 → 會後).
  Use the same conversion for word labels. Segments made only of shared spellings
  can remain ambiguous. Rare names or historical variants can still be misread. Word times are
  offset to the media clock. A zero-length word uses the speaker at that instant under
  half-open interval semantics. Keep single-speaker lines intact. For a
  hand-off, assign by word overlap and join consecutive words with the same attribution.
  A word touching detected simultaneous speech gets no speaker. Very short fragments,
  mixed support and missing timing evidence stay uncertain. Role suggestions come from
  local phrase cues in the attributed text. No role is inferred from a voiceprint.
- Match only from at least three seconds of consistent single-speaker evidence, using up
  to six intervals of at least 1.5 s each. For each person take the largest of three
  cosines. Compare the original voices directly, or apply one simulated microphone to
  either the enrollment or the query. Never compare two simulated variants. The simulated
  response attenuates low and high frequencies, convolves a decaying room tail and adds
  reproducible noise at 20 dB SNR.
- Require a score of at least 0.80. Use 0.82 when both original-to-simulated
  cosines are at least 0.90, or when a simulated view is unavailable. Compare each
  enrollment center to its own simulated center and the query to its own variant.
  This extra check only affects automatic naming. Require a lead of at least 0.12
  over the runner-up and no other session candidate for the same person. A clear
  leader from 0.72 up to the acceptance threshold can be suggested for confirmation.
  A suggestion remains uncertain. Automatic matches never update the library.
  A manual save recomputes both vectors from verified media. The library uses model id
  `campplus-zh-en-advanced-v1` and separate normalized means of original and simulated
  vectors per entry. Deletion removes both from the library. Media, independently made
  backups and historical labels survive. The private directory is excluded from course
  access, Vite filesystem serving and git.

### Recording model and dependency licenses

| Component | Upstream license and source |
| --- | --- |
| Powerset speaker segmentation | MIT, [public ONNX conversion](https://huggingface.co/onnx-community/pyannote-segmentation-3.0) |
| CAM++ zh/en advanced speaker encoder | Apache-2.0, [3D-Speaker](https://github.com/modelscope/3D-Speaker), [ONNX distribution](https://github.com/k2-fsa/sherpa-onnx/releases/tag/speaker-recongition-models) |
| Mel filter bank | Apache-2.0, [kaldi-native-fbank](https://github.com/csukuangfj/kaldi-native-fbank) |
| Runtime | MIT, [ONNX Runtime](https://github.com/microsoft/onnxruntime) and [CTranslate2](https://github.com/OpenNMT/CTranslate2) |
| Speech recognition and VAD | MIT, [Whisper](https://github.com/openai/whisper), [default converted weights](https://huggingface.co/mobiuslabsgmbh/faster-whisper-large-v3-turbo), [faster-whisper](https://github.com/SYSTRAN/faster-whisper), [Silero VAD](https://github.com/snakers4/silero-vad) |
| Traditional Chinese conversion | Apache, [opencc-python-reimplemented](https://pypi.org/project/opencc-python-reimplemented/) |
| Optional test synthesis only | GPL-3.0-or-later, [Piper](https://github.com/OHF-Voice/piper1-gpl). Check the individual [voice model cards](https://huggingface.co/rhasspy/piper-voices) separately. |

Weights, the optional synthesizer and generated test speech are downloaded or created locally.
They are excluded from the repository.

### Synthetic evaluation

See [recording-tests.md](recording-tests.md) for commands. The DER comparison uses the
same three English and Mandarin Piper voices used during development. It measures these
two scripts only. With synthesis seed 73 the clean fixture was 49.25 seconds. A different 59.67-second script
mixed tight hand-offs, overlap and noise. A 10 ms grid, optimal speaker permutation and
no collar count abstentions on speech as misses. All error components use reference
speaker-time as denominator, including concurrent speakers. CPU times are medians of
three warm runs with two ONNX threads, excluding downloads and Whisper.

| Segmentation, clustering, span cap | Clean DER (miss / false alarm / confusion) | Time | Mixed DER (miss / false alarm / confusion) | Time |
| --- | --- | ---: | --- | ---: |
| Silero pauses, online | 1.05% (0.68 / 0.37 / 0.00) | 0.321 s | 66.12% (7.08 / 1.40 / 57.64) | 0.404 s |
| Powerset, online, 10 s | 1.56% (0.49 / 1.07 / 0.00) | 0.501 s | 41.66% (16.20 / 0.79 / 24.67) | 0.609 s |
| Powerset, full session, 10 s | 1.56% (0.49 / 1.07 / 0.00) | 0.504 s | 41.66% (16.20 / 0.79 / 24.67) | 0.606 s |
| Powerset, online, 4 s | 1.56% (0.49 / 1.07 / 0.00) | 0.518 s | 18.56% (16.20 / 0.79 / 1.57) | 0.616 s |
| Powerset, full session, 4 s | 1.56% (0.49 / 1.07 / 0.00) | 0.517 s | 18.56% (16.20 / 0.79 / 1.57) | 0.619 s |

The pause method had the lowest clean DER and merged speakers on the mixed fixture.
All powerset runs marked 73.10% of overlapping frames as overlap. At either fixed
cap, online and full-session clustering tied on both fixtures. This supports short spans
on the mixed script. It does not establish a general advantage for full-session clustering.
The latter is retained for its explicit weak-score and runner-up abstention rules.

#### Cross-channel voiceprint calibration

Use a fixed permutation of Piper LibriTTS-R speaker ids. Skip the 144 voices in the
previous experiments. Use the next 192 for development, the following 160 for a
stress test, then a fresh 192 for final validation. Each split is a single gallery
with two enrollment sentences per person.
Use two different sentences per query, with known speech boundaries to isolate the
matcher. Simulate eight enrollment/query pairs per person, including laptop enrollment.
Repeat each query with its owner removed. Finally compare to each wrong person in
isolation to test small libraries where there is no runner-up. Trials share voices and
utterances and are correlated.

Development uses headset and laptop frequency responses, early reflections and a
decaying room tail, 18 dB white noise, level changes and 20 kbit/s Opus in voice mode.
The stress test changes all four sentences and uses windowed-sinc band-pass filters,
four sparse jittered reflections, 15 dB colored noise, different gains and 24 kbit/s
Opus in audio mode. Final validation changes all four sentences again. It varies
microphone roll-off across utterances, adds a presence peak, decaying comb echoes,
fan noise and 60 Hz hum at 14–21 dB SNR, and uses 16 kbit/s low-delay Opus.
Enrollment and query use separate noise and room draws. These simulators do not
call the app's channel compensation. Clean audio is a control in all three splits.

The fourth split uses 160 additional speakers, four different sentences and a
speakerphone in place of the laptop. FFmpeg applies a 410–3,400 Hz passband, two
echoes and separate headset EQ. Speakerphone audio includes colored noise at
16.5 dB SNR. Calls use 32 kbit/s Opus in voice mode. The four splits use disjoint
speakers, different sentences and different simulations from the same English
synthesis model.

#### Choosing the automatic naming thresholds

The earlier 0.85/0.90 rule was tuned for zero observed automatic errors on synthetic
voices. The first two splits had different-speaker peaks of 0.83721 and 0.88076.
In the latter split the highest scores came from two noisy laptop recordings.
This motivated the extra check when each original is very similar to its own
simulated variant. The higher cutoffs also prevented many correct identifications.

The [PR 20 reviewer](https://github.com/Yuankai619/marginalia/pull/20#pullrequestreview-6524629782)
compared cutoffs with the same matcher on labeled single-speaker excerpts from
roughly 125 real speakers. Each search used a ten-person gallery and up to six
intervals. These are the reviewer's reported correct automatic naming rates.

| Test | Earlier 0.85/0.90 | Selected 0.80/0.82 |
| --- | ---: | ---: |
| LibriSpeech, about 80 speakers across chapters | 49% | 76% |
| AISHELL, 11 speakers across halves of one recording | 66% | 93% |
| AMI, 36 speakers across meetings and microphones | 22% | 38% |
| LibriSpeech with the four difficult channel simulations | 58% | 87% |

The reviewer observed no incorrect automatic names, including searches with the
speaker absent. These small, correlated samples **cannot establish a real-world
false identification rate below 0.1%**. AISHELL used the same recording for both
sides. These experiments exclude diarization errors and do not cover similar
voices in families. The selected pair improves recall while retaining a 0.12 lead,
the extra caution for stable or incomplete channels, and a separate confirmation
step below threshold. No 0.02 channel penalty is subtracted. The original PR 14
rule used that penalty for comparisons involving a simulated channel.

#### Synthetic regression with the selected thresholds

We reran all four existing splits with 0.80/0.82. The last two are separate from
development, but were already measured under the earlier rule. The figures count
queries, except the last column, which counts comparisons in isolation.

| Split | Correct automatic / registered | Correct suggestion | No suggestion | Wrong automatic / speaker absent | Wrong suggestion when absent | One-to-one false accepts |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Development, 192 | 933/1,536 | 104 | 499 | 1/1,536 | 5 | 21/293,376 |
| Stress, 160 | 540/1,280 | 157 | 583 | 0/1,280 | 9 | 60/203,520 |
| Validation, 192 | 570/1,536 | 272 | 694 | 2/1,536 | 4 | 5/293,376 |
| Speakerphone, 160 | 874/1,280 | 157 | 249 | 3/1,280 | 7 | 10/203,520 |

No registered speaker received someone else's name automatically. The validation
peak for a different speaker was 0.82699. All 293,376 comparisons used 0.80.
In the speakerphone split, 1,314 comparisons used 0.82 (peak 0.73161) and
202,206 used 0.80 (peak 0.83548).

| Enrollment to query | Validation automatic / 192 | Suggested / 192 | Speakerphone automatic / 160 | Suggested / 160 |
| --- | ---: | ---: | ---: | ---: |
| Clean to clean | 161 | 3 | 154 | 0 |
| Clean to headset | 159 | 5 | 149 | 1 |
| Clean to Opus | 7 | 75 | 148 | 1 |
| Clean to room | 128 | 22 | 148 | 2 |
| Clean to device | 7 | 82 | 48 | 57 |
| Clean to device over Opus | 0 | 9 | 38 | 61 |
| Device to clean | 4 | 64 | 75 | 34 |
| Device to device | 104 | 12 | 114 | 1 |

The device is a laptop for validation and a speakerphone in the final split.
Several conditions change together. These results cannot isolate a codec effect.
Changing the capture setup can still prevent recognition.

Across the two validation groups, correct automatic names rose from 953/2,816
(33.84%) under 0.85/0.90 to 1,444/2,816 (51.28%). The remaining 1,372 (48.72%)
were uncertain, including 429 correct suggestions. Removing the true speaker
increased wrong automatic names from zero to **5/2,816 (0.18%)**, with 11 further
wrong suggestions requiring confirmation. Thresholds for single-entry comparisons
accepted 15/496,896 different-speaker pairs (0.0030%). A search across many entries
can produce a higher error rate. The script checks the observed one-to-one rate
against 0.1% and reports search errors separately. Confirm suggestions carefully
before saving a sample. Voice matching provides no proof of identity.
