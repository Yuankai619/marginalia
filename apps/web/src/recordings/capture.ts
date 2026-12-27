import { type Recording, request } from "./api";
import { exclusive, spool } from "./spool";

export type Source = {
  recorder: MediaRecorder;
  display?: MediaStream;
  microphone: AnalyserNode;
  system?: AnalyserNode;
  close: () => void;
};

export async function prepare(
  screen: boolean,
  ended: () => void,
): Promise<Source> {
  if (!window.isSecureContext || !navigator.mediaDevices?.getUserMedia)
    throw new Error("請用 localhost 或 HTTPS 開啟本頁，才能使用麥克風。");
  if (screen && !navigator.mediaDevices.getDisplayMedia)
    throw new Error("這個瀏覽器無法分享畫面，請改用電腦版 Chrome 或 Edge。");
  if (!window.MediaRecorder) throw new Error("這個瀏覽器不支援錄製。");
  const formats = screen
    ? ["video/webm;codecs=vp8,opus", "video/webm;codecs=vp9,opus", "video/mp4"]
    : ["audio/webm;codecs=opus", "audio/mp4"];
  const mimeType = formats.find((type) => MediaRecorder.isTypeSupported(type));
  if (!mimeType)
    throw new Error("找不到支援的錄製格式，請改用電腦版 Chrome 或 Edge。");
  const ctx = new AudioContext();
  const streams: MediaStream[] = [];
  function close() {
    for (const stream of streams)
      for (const track of stream.getTracks()) track.stop();
    if (ctx.state !== "closed") void ctx.close();
  }
  try {
    // The display picker needs the original user gesture, before mic permission.
    const display = screen
      ? await navigator.mediaDevices.getDisplayMedia({
          video: { frameRate: { ideal: 15, max: 24 }, width: { ideal: 1920 } },
          audio: true,
        })
      : undefined;
    if (display) streams.push(display);
    const mic = await navigator.mediaDevices.getUserMedia({
      audio: { echoCancellation: true, noiseSuppression: true },
    });
    streams.push(mic);
    await ctx.resume();
    const output = ctx.createMediaStreamDestination();
    const mix = ctx.createDynamicsCompressor();
    mix.connect(output);
    function input(stream: MediaStream) {
      const meter = ctx.createAnalyser();
      meter.fftSize = 1024;
      ctx.createMediaStreamSource(stream).connect(meter).connect(mix);
      return meter;
    }
    const microphone = input(mic);
    const system = display?.getAudioTracks().length
      ? input(display)
      : undefined;
    const combined = new MediaStream([
      ...output.stream.getAudioTracks(),
      ...(display?.getVideoTracks() ?? []),
    ]);
    streams.push(combined);
    const recorder = new MediaRecorder(combined, {
      mimeType,
      audioBitsPerSecond: 96000,
      ...(screen ? { videoBitsPerSecond: 2200000 } : {}),
    });
    for (const track of [
      ...mic.getAudioTracks(),
      ...(display?.getTracks() ?? []),
    ]) {
      if (track.readyState === "ended")
        throw new Error("分享已停止，請重新選擇來源。");
      track.addEventListener(
        "ended",
        () => {
          if (recorder.state !== "inactive") recorder.stop();
          else {
            close();
            ended();
          }
        },
        { once: true },
      );
    }
    return { recorder, display, microphone, system, close };
  } catch (error) {
    close();
    if (error instanceof DOMException)
      throw new Error("未取得錄製權限。請允許麥克風，錄影時也要選擇分享畫面。");
    throw error;
  }
}

export async function record(
  source: Source,
  course: string,
  title: string,
  onStart: (recording: Recording) => void,
  onSave: (status: string) => void,
  onStop: () => void,
) {
  const { recorder } = source;
  const recording = await request<Recording>("/recordings", "POST", {
    kind: source.display ? "video" : "audio",
    format: recorder.mimeType.includes("webm") ? "webm" : "mp4",
    title: title.trim() || undefined,
    course: course || null,
  });
  return exclusive(recording.id, async () => {
    const queue = await spool(recording.id);
    let count = 0;
    let writes = Promise.resolve();
    let failed = false;
    function send() {
      queue.drain().then(
        () => onSave("已儲存到本機"),
        () => onSave("上傳中斷，已暫存在瀏覽器，正在重試"),
      );
    }
    const retry = window.setInterval(send, 5000);
    try {
      await new Promise<void>((resolve, reject) => {
        recorder.ondataavailable = (event) => {
          if (!event.data.size || failed) return;
          writes = writes
            .then(async () => {
              if (failed) return;
              const max = 8 * 1024 * 1024;
              for (let offset = 0; offset < event.data.size; offset += max) {
                await queue.add(count, event.data.slice(offset, offset + max));
                count++;
              }
              send();
            })
            .catch(() => {
              failed = true;
              if (recorder.state !== "inactive") recorder.stop();
            });
        };
        recorder.onerror = () => {
          failed = true;
        };
        recorder.onstop = () => resolve();
        if (!recorder.stream.active)
          return reject(new Error("錄製來源已關閉。"));
        recorder.start(2000);
        onStart(recording);
      });
      onStop();
      source.close();
      await writes;
      if (failed)
        throw new Error("錄製中斷。請檢查磁碟空間，再復原已儲存的部分。");
      return await queue.finish(count);
    } finally {
      clearInterval(retry);
      queue.close();
    }
  });
}
