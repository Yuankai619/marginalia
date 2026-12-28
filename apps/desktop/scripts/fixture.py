"""Generate a synthetic course for trying the desktop app (docs/desktop.md):

    cd server && uv run python ../apps/desktop/scripts/fixture.py <courses folder>

Everything is made up here: drawn slides, a tone and a counter as the "recording", invented notes.
"""

import argparse
import hashlib
import subprocess
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

from marginalia import config
from marginalia.media import ffmpeg_exe
from marginalia.store import Course, write_json, write_text

FONTS = ["/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", "/System/Library/Fonts/PingFang.ttc",
         "C:/Windows/Fonts/msjh.ttc"]

TITLES = ["行程排程的目標", "先到先服務", "最短工作優先", "輪轉法", "優先權與飢餓", "多層佇列", "即時排程", "小結"]

NOTE_1 = """這一頁在講==排程器要滿足的目標==，老師在 [00:12](video:lecture-1?t=12) 強調它們會**互相衝突**。

## 五個指標

- CPU 使用率：讓 CPU 不要閒著
- 產出量（throughput）
- 等待時間，記成 $T_w = T_f - T_a - T_b$
  1. 到達
  2. 完成

> [!IMPORTANT]
> 平均等待時間 ==不是== 回應時間，見 [00:25](video:lecture-1?t=25)。

> [!TIP]
> 用甘特圖算，不容易漏。

$$
\\bar{W} = \\frac{1}{n} \\sum_{i=1}^{n} \\left( f_i - a_i - b_i \\right)
$$

| 演算法 | 平均等待 | 會飢餓嗎 |
| --- | ---: | :---: |
| FCFS | 17 ms | 否 |
| ==SJF== | 7 ms | 會 |

```c
while (ready_queue != NULL) {
    run(pick_next());   // 選下一個行程
}
```

```mermaid
flowchart LR
  A["新建"] --> B["就緒"]
  B --> C["執行"]
  C --> D["結束"]
  C --> B
```

![狀態圖](assets/狀態圖.svg)

<details>
<summary>為什麼 FCFS 會慢？</summary>

短工作排在長工作後面，稱為 **convoy effect**。

</details>
"""


def slide(index: int, title: str, font: str | None) -> Image.Image:
    image = Image.new("RGB", (1600, 900), "#fbfaf6")
    draw = ImageDraw.Draw(image)
    load = (lambda size: ImageFont.truetype(font, size)) if font else (lambda size: ImageFont.load_default(size))
    draw.rectangle((0, 0, 1600, 14), fill="#1f6f6b")
    draw.text((110, 110), title, font=load(76), fill="#1c1c1a")
    for line, text in enumerate(("合成教材，只用來測試", f"第 {index} 頁的第二個重點", "CPU burst 與 I/O burst 交替出現")):
        draw.ellipse((118, 318 + line * 110, 134, 334 + line * 110), fill="#1f6f6b")
        draw.text((165, 290 + line * 110), text, font=load(46), fill="#3a3a36")
    for bar in range(5):
        left = 170 + bar * 190
        draw.rectangle((left, 680, left + 170, 760), fill=("#cfe3e0", "#1f6f6b")[bar % 2])
    draw.text((1450, 820), str(index), font=load(36), fill="#77776f")
    return image


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("courses", type=Path)
    config.COURSES_DIR = courses = parser.parse_args().courses
    font = next((name for name in FONTS if Path(name).exists()), None)

    course = Course("os-demo")
    course.save_info({"title": "作業系統（合成）", "subtitle": "測試學期", "hiddenDecks": ["syllabus"]})
    course.save_manifest({
        "decks": [
            {"id": "ch5", "title": "第五章 CPU 排程", "date": "2026-11-03", "source": "materials/ch5.pdf",
             "slideCount": len(TITLES), "rendered": True},
            {"id": "ch6", "title": "第六章 同步", "date": "2026-11-10", "source": "materials/ch6.pdf", "slideCount": 2, "rendered": True},
            {"id": "syllabus", "title": "課程說明", "source": "materials/syllabus.pdf", "slideCount": 1, "rendered": True},
        ],
        "videos": [{"id": "lecture-1", "title": "第五週上課錄影", "duration": 60, "date": "2026-11-03",
                    "source": "materials/lecture-1.mp4"}],
    })
    for deck, titles in (("ch5", TITLES), ("ch6", ["臨界區間", "號誌"]), ("syllabus", ["評分方式"])):
        write_json(course.deck_path(deck, "slides.json"),
                   [{"index": n, "title": title} for n, title in enumerate(titles, 1)])
        for n, title in enumerate(titles, 1):
            image = slide(n, title, font)
            for folder, width in (("slides", 1600), ("thumbs", 320)):
                path = Path(course.deck_path(deck, folder, f"{n:03d}.webp"))
                path.parent.mkdir(parents=True, exist_ok=True)
                image.resize((width, width * 9 // 16)).save(path, "WEBP")

    def note(index: int, status: str, body: str) -> None:
        write_text(course.note_path("ch5", index), f"---\nstatus: {status}\nupdatedAt: 2026-11-04T00:00:00Z\n---\n{body}")

    note(1, "reviewed", NOTE_1)
    note(2, "generated", "先到的工作先做完。[00:22](video:lecture-1?t=22)\n\n> [!WARNING]\n> 平均等待時間取決於==到達順序==。\n")
    note(3, "edited", "最短的工作先做，平均等待時間最小。\n")
    write_text(course.path("notes", "ch5", "assets", "狀態圖.svg"),
               '<svg xmlns="http://www.w3.org/2000/svg" width="420" height="120"><g fill="none" stroke="#1f6f6b" '
               'stroke-width="3"><circle cx="70" cy="60" r="40"/><circle cx="350" cy="60" r="40"/>'
               '<path d="M112 60h192m-14-9 14 9-14 9"/></g></svg>')

    def digest(text: str) -> str:
        return hashlib.sha256(text.strip().encode()).hexdigest()[:16]

    finding = {"reviewer": "correctness", "severity": "high", "quote": "平均等待時間", "problem": "公式少了抵達時間。",
               "fix": "補上 $a_i$。"}
    low = {"reviewer": "style", "severity": "low", "quote": "", "problem": "第一段可以再短一點。", "fix": ""}
    write_json(course.path("generated", "reviews", "ch5", "001.json"),
               {"noteHash": digest(NOTE_1), "revised": True, "reviewedAt": "2026-11-04T08:00:00Z",
                "findings": [finding, low], "unresolved": [low | {"severity": "medium"}]})

    write_json(course.path("generated", "alignment.json"), {"segments": [
        {"video": "lecture-1", "deck": "ch5", "slide": n, "start": (n - 1) * 10, "end": n * 10} for n in range(1, 6)
    ] + [{"video": "lecture-1", "deck": None, "slide": None, "start": 50, "end": 60}]})
    write_json(course.video_path("lecture-1", "transcript.json"), {"segments": [
        {"start": n * 5, "end": n * 5 + 5, "text": f"這是第 {n + 1} 句合成逐字稿，講到{TITLES[min(n // 2, 7)]}。"}
        for n in range(12)]})
    video = Path(course.path("materials", "lecture-1.mp4"))
    video.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run([ffmpeg_exe(), "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=30:duration=60",
                    "-f", "lavfi", "-i", "sine=frequency=330:duration=60", "-c:v", "libx264", "-preset", "ultrafast",
                    "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest", str(video)], check=True)

    exam = Path(course.path("exams", "midterm"))
    write_json(exam / "exam.json", {"title": "期中考", "scope": {"decks": ["ch5"]}, "options": {"minutes": 30}})
    for n, (title, body) in enumerate((
        ("排程的指標", "> [!IMPORTANT]\n> ==等待時間==與回應時間不同。\n\n![行程排程的目標](slide:ch5/1)\n"),
        ("常考的計算", "平均等待 $\\bar{W}$ 的算法：\n\n1. 畫甘特圖\n2. 代公式\n"),
    ), 1):
        write_text(exam / "handout" / f"{n:03d}.md", f"---\nsection: {n}\ntitle: {title}\nstatus: generated\n---\n\n{body}")
    write_json(exam / "quiz.json", {"version": 1, "hash": "h1", "questions": [
        {"id": "q1", "type": "choice", "origin": "past", "prompt": "哪個演算法的平均等待時間 $\\bar{W}$ 最小？", "points": 2,
         "options": [{"id": "A", "text": "FCFS"}, {"id": "B", "text": "SJF"}, {"id": "C", "text": "RR"}],
         "answer": ["B"], "solution": "SJF 是**最佳**的。", "topic": "排程"},
        {"id": "q2", "type": "choice", "origin": "new", "prompt": "哪些可能造成飢餓？", "points": 2, "multiple": True,
         "options": [{"id": "A", "text": "SJF"}, {"id": "B", "text": "優先權"}, {"id": "C", "text": "RR"}],
         "answer": ["A", "B"], "solution": "RR 不會。"},
        {"id": "q3", "type": "fill", "origin": "new", "prompt": "短工作卡在長工作後面稱為 ___ effect。", "points": 2,
         "blanks": [["convoy"]], "solution": "Convoy effect。"},
        {"id": "q4", "type": "short", "origin": "new", "prompt": "說明輪轉法的 quantum 太大會怎樣。", "points": 4,
         "solution": "退化成 FCFS。", "rubric": [{"point": "指出退化成 FCFS", "points": 3}, {"point": "說明原因", "points": 1}]},
    ]})
    print(f"Generated the demo course in {courses}")


if __name__ == "__main__":
    main()
