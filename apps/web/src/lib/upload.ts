/** At 100% the server is unpacking the files, even if we leave the page. */
export function uploadProgress(sent: number | null) {
  if (sent === null) return null;
  const percent = Math.floor(sent * 100);
  const canCancel = sent < 1;
  return {
    percent,
    canCancel,
    title: canCancel ? "正在上傳" : "正在整理檔案",
    hint: canCancel
      ? `已傳 ${percent}%，請先不要關閉這一頁`
      : "檔案已傳完，離開後仍會繼續整理。",
  };
}
