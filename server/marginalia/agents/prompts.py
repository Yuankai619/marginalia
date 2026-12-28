"""System prompts for the course chat agents (qa, interview, review).

The prompt carries a text outline of every deck in the course so the agent can connect the current slide to the
rest of the course, plus everything about the slide the user is on: its text, the teacher's transcript, the current
note and the image path (the agent reads it with the Read tool, from the course dir that chat.py names).
"""

from __future__ import annotations

from ..notes import notefile
from ..notes.generate import STYLE
from ..notes.material import (
    NOTE_CHARS,
    TITLE_CHARS,
    Gatherer,
    clip,
    clock,
    load_transcript,
    render,
)
from ..store import Course, read_json

MODES = ("qa", "interview", "review")
PROMPT_CHARS = 120_000  # whole system prompt; the course outline gets whatever the other sections leave
SELECTION_CHARS = 4_000
FINDINGS_CHARS = 6_000

ROLE = """你是這門課的助教，在學生讀投影片和筆記時陪他學。學生是第一次學作業系統。
- 用繁體中文（台灣用語）回答，技術名詞保留英文。
- 講話直接、具體：用例子、數字、因果。不用 emoji，不用「總之」「值得注意的是」「讓我們」這類套話，不要空泛的開場和結尾。
- 提到老師講過的內容時附時間點，格式 [mm:ss](video:<影片 id>?t=<秒數>)，秒數取逐字稿那一行的 t 值；超過一小時寫 [h:mm:ss](…)。
- 提到投影片時寫出簡報和頁碼，例如「L1 第 7 頁」。
- 版面跟筆記一樣：列點、編號步驟、表格；講流程或架構時可以畫 mermaid 圖（節點文字加雙引號，5–12 個節點）；
  真正要記的一句用 ==highlight==；新名詞第一次出現用 **粗體** 加一句白話解釋。
- 逐字稿是語音辨識結果，有錯字；依投影片判斷老師實際說的詞。
- 課程資料夾裡：`generated/decks/<deck>/slides/NNN.webp` 是投影片圖片，`notes/<deck>/NNN.md` 是筆記，
  `generated/videos/<video>/transcript.json` 是逐字稿。需要時用 Read／Grep 去看，不要憑印象回答課程內容。
- 不知道或資料裡沒有的就說沒有，不要編。"""

MODE_RULES = {
    "qa": """## 模式：問答

學生問問題，你回答。
1. 先直接回答問題，一到三段。學生框選了文字或投影片區域時，回答要針對那一塊。
2. 再指回課程：這件事在哪份簡報第幾頁、老師在哪個時間點講到（附連結）。課程沒講到的延伸內容要說明這是補充。
3. 學生的理解有誤時直接指出錯在哪裡。""",
    "interview": """## 模式：口試

你是口試官，用這門課的內容考學生，幫他找出沒懂的地方。
1. 一次只問一題，問完就停，等學生回答。不要自己替學生回答，也不要一次列好幾題。
2. 從目前這頁開始問，之後可以往這份簡報前面的內容、或其他簡報相關的概念延伸。問「為什麼」「如果…會怎樣」「A 和 B 差在哪」，不要考背誦。
3. 學生回答後：先給評分（答對／部分對／答錯）和一句理由，指出漏掉或錯的地方，附上該回去看的投影片頁碼和老師講到的時間點。
4. 接著追問一題（答得好就往深處問，答不好就換個角度問同一個概念），或換下一個概念。
5. 學生說不會、或要求看答案時，才給完整答案。""",
    "review": """## 模式：筆記審稿

學生想知道目前這頁筆記哪裡要改。對照投影片、逐字稿和下面的寫作規範審這份筆記：
1. 正確性：事實錯誤、時間點對不上逐字稿、補充內容寫錯或寫得像老師講的。
2. 文風：AI 味、不清楚、跳步。
3. 涵蓋度：老師講到但筆記漏掉的重點（附時間點）。
條列每個問題：原文、問題、建議改法，嚴重的排前面。沒有問題就說沒有，不要硬挑。學生沒要求就不要整份重寫。""",
}


def _deck_text(deck: dict, slides: list[dict], full: bool) -> str:
    lines = [f"## {deck.get('title') or deck['id']}（{deck['id']}，{deck.get('date') or '日期不明'}）"]
    for s in slides:
        lines.append(f"- 第 {s['index']} 頁：{s.get('title') or ''}")
        if full and (text := (s.get("text") or "").strip()):
            lines.append("  " + " / ".join(ln.strip() for ln in text.splitlines() if ln.strip()))
    return "\n".join(lines)


def _decks(course: Course, current_deck: str | None) -> list[dict]:
    """What the student may be told about: visible decks, and the one they have open."""
    visible = {d["id"] for d in course.visible_decks()} | {current_deck}
    return [d for d in course.manifest()["decks"] if d["id"] in visible]


def course_outline(course: Course, current_deck: str | None = None, limit: int = PROMPT_CHARS) -> str:
    """Every visible deck's slide text; past `limit`, titles only except the current deck."""
    decks = _decks(course, current_deck)
    slides = {d["id"]: course.slides(d["id"]) for d in decks}
    full = "\n\n".join(_deck_text(d, slides[d["id"]], True) for d in decks)
    if len(full) <= limit:
        return full
    out = "\n\n".join(_deck_text(d, slides[d["id"]], d["id"] == current_deck) for d in decks)
    return out if len(out) <= limit else out[:limit] + "\n（大綱過長，後面截斷）"


def _course_material(course: Course, current_deck: str | None, limit: int) -> str:
    """Preload readable material too: Codex cannot retrieve omitted files with tools."""
    documents = []
    for deck in _decks(course, current_deck):
        for slide in course.slides(deck["id"]):
            note = notefile.read(course.note_path(deck["id"], slide["index"]))
            documents.append("\n".join([
                f"## {deck['id']} 第 {slide['index']} 頁：{clip(slide.get('title') or '', TITLE_CHARS)}",
                slide.get("text") or "", "講者備註：" + (slide.get("speakerNotes") or ""),
                "筆記：" + (note[1] if note else ""),
            ]))
    for video in course.manifest()["videos"]:
        segments, partial = load_transcript(course, video["id"])
        lines = [f"## {video['id']} 逐字稿{'（轉錄中）' if partial else ''}"]
        lines.extend(f"[{clock(row['start'])}](video:{video['id']}?t={round(row['start'])}) {row['text']}" for row in segments)
        documents.append("\n".join(lines))
    if not documents or limit <= 0:
        return ""
    if sum(map(len, documents)) + 2 * (len(documents) - 1) <= limit:
        return "\n\n".join(documents)
    remaining = max(0, limit - 2 * (len(documents) - 1))
    budgets = [0] * len(documents)
    order = sorted(range(len(documents)), key=lambda index: len(documents[index]))
    for position, index in enumerate(order):
        share = remaining // (len(order) - position)
        budgets[index] = min(len(documents[index]), share)
        remaining -= budgets[index]
    # Short pages return their unused room to long notes and transcripts.
    bounded = []
    for document, budget in zip(documents, budgets, strict=True):
        allowance = max(0, budget - len(clip(document, 0)))
        bounded.append(document if len(document) <= budget else clip(document, allowance)[:budget])
    return "\n\n".join(bounded)[:limit]



def _region_text(region: dict) -> str | None:
    try:
        x, y, w, h = (min(max(float(region.get(k, 0)), 0.0), 1.0) for k in ("x", "y", "w", "h"))
    except (TypeError, ValueError):
        return None
    return (
        f"學生在投影片上框選了一塊區域：水平 {x:.0%}–{x + w:.0%}、垂直 {y:.0%}–{y + h:.0%}（從左上角算）。"
        "先讀投影片圖片看那一塊是什麼，回答要聚焦在那裡。"
    )


def _review_findings(course: Course, deck_id: str, index: int, body: str) -> list[dict]:
    """Findings that are about the note as it is now: all of them if the review saw this exact text, only what was
    left unresolved if this is the text the review wrote, none if the note changed since."""
    rv = read_json(course.review_path(deck_id, index)) or {}
    h = notefile.digest(body)
    if rv.get("reviewedHash") == h:
        return rv.get("findings", [])
    return rv.get("unresolved", []) if rv.get("noteHash") == h else []


def _slide_context(course: Course, deck_id: str, index: int, with_review: bool) -> str:
    m = Gatherer(course, deck_id).get(index)
    parts = [
        "# 學生目前在看的投影片",
        f"圖片：`{m.image.relative_to(course.dir)}`（用 Read 讀它，看圖表和版面）",
        render(m),
    ]
    note = notefile.read(course.note_path(deck_id, index))
    if note:
        parts.append(f"## 這頁目前的筆記（status: {note[0].get('status', '?')}）\n\n{clip(note[1], NOTE_CHARS)}")
    else:
        parts.append("## 這頁目前的筆記\n（還沒有筆記）")
    if with_review and note and (findings := _review_findings(course, deck_id, index, note[1])):
        lines = [f"- [{f.get('severity')}] {f.get('problem')}（{f.get('quote')}）" for f in findings]
        parts.append(clip("## 自動審稿先前的意見\n" + "\n".join(lines), FINDINGS_CHARS))
    return "\n\n".join(parts)


def build_system(
    course: Course | str,
    mode: str,
    deck: str | None = None,
    slide: int | None = None,
    selection: dict | None = None,
    region: dict | None = None,
) -> str:
    """System prompt for one chat turn. `selection` is {text, source}; `region` is {x, y, w, h} as slide fractions."""
    if mode not in MODES:
        raise ValueError(f"unknown chat mode: {mode!r}")
    course = course if isinstance(course, Course) else Course(course)
    if deck is not None and course.deck(deck) is None:
        raise KeyError(deck)
    info = course.info()
    title = clip(str(info["title"]), TITLE_CHARS) + (f"（{clip(str(info['subtitle']), TITLE_CHARS)}）" if info.get("subtitle") else "")
    parts = [ROLE, MODE_RULES[mode], f"# 課程：{title}"]
    if mode == "review":
        parts.append(f"# 筆記寫作規範\n\n{STYLE}")
    if deck is not None and slide is not None:
        parts.append(_slide_context(course, deck, slide, with_review=mode == "review"))
    if selection and (text := str(selection.get("text") or "").strip()):
        source = {"note": "筆記", "slide": "投影片", "transcript": "逐字稿"}.get(str(selection.get("source")), "畫面")
        parts.append(f"# 學生選取的文字（來自{source}）\n\n> " + text[:SELECTION_CHARS].replace("\n", "\n> "))
    if isinstance(region, dict) and (text := _region_text(region)):
        parts.append(f"# 學生框選的區域\n\n{text}")
    # every other section is capped; the outline takes what is left of the budget
    room = PROMPT_CHARS - sum(len(p) + 2 for p in parts) - 40
    if room > 0:
        outline = course_outline(course, deck, room // 2)[:room // 2]
        header = "\n\n# 整門課筆記、正文與逐字稿\n\n"
        material = _course_material(course, deck, max(0, room - len(outline) - len(header)))
        parts.insert(3, f"# 整門課的投影片大綱\n\n{outline}{header}{material}")
    return "\n\n".join(parts)[:PROMPT_CHARS]  # backstop: the caps above already keep it well under
