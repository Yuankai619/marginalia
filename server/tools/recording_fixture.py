"""Generate synthetic local test audio from three optional Piper voices."""

import json
import os
import wave
from pathlib import Path

import numpy as np
import onnxruntime as ort
from piper_tts.voice import PiperConfig, PiperVoice

root = Path(os.environ["RECORDING_FIXTURES"])
ort.set_seed(73)
options = ort.SessionOptions()
options.intra_op_num_threads = 2
voices = ["en_US-lessac-medium", "en_US-ryan-medium", "zh_CN-huayan-medium"]
lines = [
    [
        "Welcome to the morning meeting. We will discuss the computer networks project.",
        "What happens when the server loses an important packet during transmission?",
        "We need to review the schedule together before making any changes.",
        "The final deadline for this project will be the first Monday in June.",
        "Today we will learn about memory allocation in modern operating systems.",
        "Every application shares access to the processor and to physical memory.",
        "We have enough time to explore this example before the end of class.",
        "Please open the textbook and turn to the second chapter on scheduling.",
        "Thank you all for joining this afternoon. We should start with the budget.",
        "Let us try this again with a faster computer and a different network.",
    ],
    [
        "I have a question about the network. How do we know the packet arrived?",
        "We could try sending the same message several times to check the result.",
        "I can prepare the final report and send it to you tomorrow morning.",
        "Does this mean that the previous test is no longer useful for our work?",
        "Could you explain why the system needs virtual memory and a page table?",
        "What if the machine does not have enough space for every process?",
        "I think the diagram shows two computers connected through a new switch.",
        "Please tell me when the next meeting begins so I can invite my team.",
        "We received new information about the project at the end of last week.",
        "Do you have a few minutes to discuss the results of the experiment?",
    ],
    [
        "今天我們一起討論網路傳輸的基本原理，請大家打開課本。",
        "如果資料沒有送到，電腦就要再傳一次，這樣大家明白嗎？",
        "這個問題很重要，我們可以從另外一個角度來思考。",
        "下個星期的報告，請記得準備好自己的投影片。",
        "上次我們介紹了記憶體的管理，今天要繼續討論。",
        "老師，我有一個問題，請問這個步驟可以省略嗎？",
        "如果同時有兩個人修改資料，可能發生什麼事情？",
        "我明天會把新的資料整理好，再寄給大家參考。",
        "今天的會議就到這裡，謝謝大家的參與。",
        "我們先看看這個例子，再決定下一步要怎麼做。",
    ],
]
speech = {}
for i, voice in enumerate(voices):
    p = root / "voices" / (voice + ".onnx")
    v = PiperVoice(
        ort.InferenceSession(str(p), options),
        PiperConfig.from_dict(json.loads(Path(str(p) + ".json").read_text())),
    )
    for j, line in enumerate(lines[i]):
        x = np.concatenate([c.audio_float_array for c in v.synthesize(line)])
        x = np.interp(
            np.arange(0, len(x), v.config.sample_rate / 16000), np.arange(len(x)), x
        )
        idx = np.flatnonzero(abs(x) > 0.018)
        speech[i, j] = x[max(0, idx[0] - 320) : idx[-1] + 320] * 0.53
    print(
        "Synthetic voice",
        i,
        "seconds",
        sum(len(speech[i, j]) for j in range(10)) / 16000,
        flush=True,
    )


def generate(name, order, offsets, noise=0):
    mix = np.zeros(16000 * 180)
    end = 8000
    ref = []
    for n, (i, j) in enumerate(order):
        x = speech[i, j]
        start = end + int(offsets[n % len(offsets)] * 16000)
        end = start + len(x)
        ref.append([start / 16000, end / 16000, i])
        mix[start:end] += x
    x = mix[: end + 8000] + np.random.default_rng(321).normal(0, noise, end + 8000)
    with wave.open(str(root / (name + ".wav")), "wb") as f:
        f.setparams((1, 2, 16000, 0, "NONE", ""))
        f.writeframes((np.clip(x, -1, 1) * 32767).astype("<i2").tobytes())
    (root / (name + ".json")).write_text(json.dumps(ref))


generate("clean", [(i, j) for j in range(4) for i in (0, 1, 2)], [0.45])
generate(
    "mixed",
    [(i, j) for j in range(4, 10) for i in (2, 0, 1)],
    [0.2, -0.95, 0.03, 0.42, -0.45, 0.1],
    0.002,
)
generate("first", [(0, 0), (1, 0), (2, 0), (0, 1), (1, 1), (2, 1)], [0.5])
generate("second", [(2, 4), (1, 4), (0, 4), (1, 5), (2, 5), (0, 5)], [0.5])
