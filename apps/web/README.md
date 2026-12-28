# Web 介面

`pnpm dev` 使用 local API；明確指定 `VITE_MARGINALIA_MODE=mock` 才會使用示範資料與假 Agent 回覆。
`pnpm build` 固定使用 static adapter，只讀 `/data/...` 與公開投影片資產並隱藏修改、生成與 Agent。

## 驗證

`pnpm check` 會執行前端檢查與影片連結單元測試，涵蓋 Unicode ID、URL 編碼、非法 ID、時間點與 scheme 限制，以及工作進度文字、閱讀位置，以及草稿的每一條規則（`src/lib/drafts.ts` 開頭列出）。

先啟動 Vite 與建置預覽（不同終端）：

```sh
pnpm --filter @marginalia/web dev --host 127.0.0.1 --port 5173
pnpm build
pnpm --filter @marginalia/web exec vite preview --host 127.0.0.1 --port 5191
```

使用環境既有的 Playwright 執行，不新增專案依賴；若模組在別處，透過 `NODE_PATH` 指向其 node_modules：

```sh
node scripts/web-regression.cjs
```

可用 `WEB_LOCAL_URL`／`WEB_STATIC_URL` 改測試位址（例如另一個 worktree 的 Vite 跑在 5174，就設 `WEB_LOCAL_URL=http://127.0.0.1:5174`），`CHROME_PATH` 改瀏覽器路徑。
測試攔截所有 API，以極小合成資料驗證 local/static HTTP 形狀、草稿保護、筆記檢查卡片、貼上圖片上傳、圖片與影片來源、圈選和選取文字（「問助教」）、助教 SSE、multipart 上傳、掃描、工作 SSE 重連、重新載入後的草稿與工作進度、失敗後重試、刪除後復原、兩個分頁編輯同一份筆記、忙碌或關掉的分頁、圖片上傳到一半關頁、沒有瀏覽器鎖的環境、錄製與聲紋頁面、最後幾個字與慢速儲存、考試範圍、匯入匯出各步驟的失敗，以及 320px 和 375px 手機版。
同時跑幾個情境看 CPU 核心數（2 到 6 個，可用 `WEB_SCENARIOS` 指定），全部跑完約 40 秒。失敗的情境會逐一列出，並附上各頁當時顯示的文字、頁面錯誤和沒有載入的本機檔案，用來分辨是頁面沒載入還是行為不對。設 `WEB_SHOTS=<目錄>` 會另存失敗當下的截圖。
它不會對真實課程建立工作或呼叫模型。`WEB_SCREENSHOTS=<目錄>` 可另存桌面與手機截圖。
`screenshots/` 只含測試生成的畫面；真實課程驗證產物保留在 git 忽略的 `.orch/`。

## 開發時接別的後端

`MARGINALIA_API` 決定 Vite 把 `/api`、`/files` 轉到哪裡（預設 `http://127.0.0.1:8765`）。在第二個 checkout 測試時：

```sh
MARGINALIA_API=http://127.0.0.1:8766 pnpm --filter @marginalia/web dev --port 5174
```

## 元件來源

`src/components/agent/`、`src/components/ui/`（button、popover、dialog、tooltip、resize-handle）與 `src/styles/app.css`
的 token 和助教動畫改寫自 [open-slide](https://github.com/open-slide/open-slide)（MIT, Copyright (c) 2026 Yiwei Ho），
檔案開頭都有註記，授權全文見 `THIRD_PARTY_NOTICES.md`。筆記編輯器用 CodeMirror 6（MIT），預覽與閱讀頁共用 `Markdown.tsx`。
