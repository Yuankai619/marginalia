"""Opt-in opening-word and prompt-leak check on local synthetic speech."""

import argparse
import json
import os
import re
import tempfile
from pathlib import Path

import numpy as np
import onnxruntime as ort
from piper_tts.voice import PiperConfig, PiperVoice, SynthesisConfig

from marginalia import config
from marginalia.recordings import attribution, speech
from marginalia.recordings.diarize import Turn
from marginalia.recordings.models import RATE
from marginalia.store import Course, write_json

# Each line starts a separate decoder call, as at a speaker change.
SHORT = [
    ("en", "I mentioned that", "I mentioned that last week."),
    ("en", "mentioned that", "Mentioned that the answer was yes."),
]
LINES = [
    ("zh", "我覺得", "我覺得第二組的報告比較完整。"),
    (
        "en",
        "mentioned that",
        "Mentioned that we should take another look at the network.",
    ),
    ("mixed", "今天我們", "今天我們要討論|TCP and IP.|這兩個名詞的差別。"),
    ("zh", "老師", "老師，我有一個問題，請問這個步驟可以省略嗎？"),
    ("en", "please open", "Please open the textbook and turn to the second chapter."),
    ("mixed", "請大家", "請大家打開|PDF|檔案，看看第一頁的圖表。"),
    ("zh", "下個星期", "下個星期的報告，請記得準備好自己的投影片。"),
    (
        "en",
        "we need",
        "We need to review the schedule together before making any changes.",
    ),
    ("mixed", "我們先", "我們先檢查|CPU|的使用率，再決定下一步。"),
    ("zh", "這個問題", "這個問題很重要，我們可以從另外一個角度來思考。"),
    ("en", "you mentioned that", "You mentioned that the project had a new deadline."),
    ("en", "please remember", "Please remember to check your email."),
    ("zh", "我明天", "我明天會把資料寄給大家。"),
]


# Simplified input to the synthesizer. Check target phrases, including ones
# made entirely of shared characters, at real Whisper segment boundaries.
CONVERSION = [
    ("zh", "然後 後面 裡面", "然后我们来看后面的内容，里面有两个重点。"),
    ("zh", "後果 之後", "这个后果很严重，所以之后要特别注意。"),
    ("zh", "製造 裡面 準確", "制造过程里面，价格和准确率都很重要。"),
    ("zh", "裡面", "课本里面有很多不同的例子。"),
    ("zh", "後面", "请大家看后面的三张图片。"),
    ("zh", "之後", "完成实验之后，我们再来讨论结果。"),
    ("zh", "最後", "最后我们来回答同学们的问题。"),
    ("zh", "以後", "以后每个星期都要交一份报告。"),
    ("zh", "然後", "先检查资料，然后把数字写在表格里。"),
    ("zh", "後面", "请把答案写在题目的后面。"),
    ("zh", "裡面", "我们在教室里面做了一个小实验。"),
    ("zh", "準確", "测量的结果一定要准确。"),
    ("zh", "然後", "我们先复习第一章，然后继续上课。"),
    ("zh", "後來", "后来我们发现了另外一个问题。"),
    ("zh", "裡面", "这里面的每一个步骤都很重要。"),
    ("zh", "之後", "讨论之后请大家写下自己的看法。"),
    ("mixed", "然後", "然后我们来介绍一个新的概念，|machine learning."),
    ("mixed", "裡面", "这个文件里面有两种格式，|PDF and Word."),
    ("mixed", "後面", "后面我们会用到一种工具，|Python."),
    ("mixed", "最後", "最后请大家记住这个英文单词，|network."),
    ("mixed", "之後", "下载之后请打开这个文件，|read me."),
    ("mixed", "裡面 怎麼", "接下来我们看一下电脑里面的|CPU|是怎么工作的。"),
    ("mixed", "然後", "我们先安装软件，然后打开|Visual Studio Code."),
    ("mixed", "後面", "请大家看后面的英文标题，|operating system."),
]


def synthesize(root, lines, pad):
    ort.set_seed(192)
    options = ort.SessionOptions()
    options.intra_op_num_threads = 2
    voices = {}
    for key, name in [
        ("en", "en_US-lessac-medium"),
        ("zh", "zh_CN-huayan-medium"),
        ("ryan", "en_US-ryan-medium"),
    ]:
        model = root / "voices" / f"{name}.onnx"
        voices[key] = PiperVoice(
            ort.InferenceSession(str(model), options),
            PiperConfig.from_dict(json.loads(Path(str(model) + ".json").read_text())),
        )
    audio, turns = [], []
    offset = 0

    def render(text, key):
        voice = voices[key]
        # Pipes splice English speech into Mandarin sentences. Keep the natural
        # pauses and the initial unvoiced consonants.
        cfg = SynthesisConfig(length_scale=1.2 if key != "zh" else None)
        src = np.concatenate([c.audio_float_array for c in voice.synthesize(text, cfg)])
        x = np.interp(
            np.arange(0, len(src), voice.config.sample_rate / RATE),
            np.arange(len(src)),
            src,
        )
        return (x * 16000).astype("<i2")

    for index, (_, _, text) in enumerate(lines):
        english = "ryan" if index % 2 else "en"
        chunks = [render(t, english if t.isascii() else "zh") for t in text.split("|")]
        pcm = np.pad(np.concatenate(chunks), pad)
        audio.append(pcm)
        turns.append(
            Turn(offset / RATE, (offset + len(pcm)) / RATE, speaker=f"s{index % 2 + 1}")
        )
        offset += len(pcm)
    return np.concatenate(audio), turns


def normalize(text):
    return re.sub(r"[^a-z0-9\u4e00-\u9fff]", "", text.lower())


def check(lines, pad, slides, *, conversion=False):
    root = Path(os.environ["RECORDING_FIXTURES"])
    pcm, turns = synthesize(root, lines, pad)
    course = Course("with-slides" if slides else "without-slides")
    course.materials.mkdir(parents=True)
    course.save_info({"title": "複審二"})
    (course.materials / "test.wav").touch()
    course.save_manifest(
        {
            "videos": [{"id": "test", "source": "materials/test.wav"}],
            "decks": [{"id": "d", "source": "materials/d.pdf"}] if slides else [],
        }
    )
    if slides:
        write_json(course.deck_path("d", "slides.json"), [{"title": "QuasarXylophone"}])

    def progress(fraction, _):
        if conversion:
            print("Transcribed", round(fraction * 100), "%", flush=True)

    result = speech.decode(course, "test", pcm, turns, progress)
    attributed = attribution.assign(result["segments"], turns)
    misses = leaks = 0
    for turn, (lang, opening, _) in zip(turns, lines, strict=True):
        segments = [
            s
            for s in result["segments"]
            if turn.start - 0.001 <= s["start"] < turn.end - 0.001
        ]
        text = " ".join(s["text"] for s in segments)
        words = " ".join(w["text"] for s in segments for w in s["words"])
        assigned = " ".join(
            s["text"]
            for s in attributed
            if turn.start - 0.001 <= s["start"] < turn.end - 0.001
            and s["speaker"] == turn.speaker
        )
        ok = all(
            all(word in normalize(part) for word in opening.split())
            if conversion
            else normalize(part).startswith(normalize(opening))
            for part in (text, words, assigned)
        )
        leaks += int(
            any(
                marker in normalize(text + words)
                for marker in ("複審", "lecture", "課程", "穿插", "quasar", "xylophone")
            )
        )
        misses += int(not ok)
        print(lang, "ok" if ok else "miss", text, flush=True)
    print(
        config.WHISPER_MODEL,
        "clips",
        len(turns),
        "missed phrases" if conversion else "missed openings",
        misses,
        "prompt leaks",
        leaks,
    )
    return not misses and not leaks


def run(model_name, folder, conversion=False):
    config.COURSES_DIR = folder / "courses"
    config.WHISPER_MODEL = model_name
    if conversion:
        assert check(CONVERSION, RATE // 5, slides=False, conversion=True)
        return
    # At a speaker change without slides the old prompt could replace this reply.
    short = check(SHORT, RATE // 5, slides=False)
    regular = check(LINES, 0, slides=True)
    assert short and regular


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("model", choices=["large-v3-turbo", "small"])
    parser.add_argument("--conversion", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=os.environ["RECORDING_FIXTURES"]) as folder:
        run(args.model, Path(folder), args.conversion)
