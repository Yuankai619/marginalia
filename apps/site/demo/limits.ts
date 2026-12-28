// What needs the server or a model is switched off here, so that everything that can be pressed also works.
import { address } from "./router";

const HINT = "示範裡停用，安裝後就可以用";
/** Page, controls on it, and which of them by name. */
const off: [page: RegExp, selector: string, name?: RegExp][] = [
  [/./, "button", /^(新增課程|改名或移動|對話紀錄)$|示範，不呼叫模型/],
  // The course home.
  [
    /^\/c\/[^/]+$/,
    "button, [role=menuitem]",
    /^(產生筆記|選擇檔案|重新掃描資料夾|新增考試|修改名稱|刪除課程|「.+」的更多動作|修正 .+)$/,
  ],
  [/^\/c\/[^/]+$/, "details [aria-hidden] button"],
  // The reader. The assistant has a button to check the notes too, and that one answers.
  [/\/d\//, "button", /^(這頁筆記的更多動作|插入圖片)$/],
  [/\/d\//, "[role=tabpanel] button", /^檢查這頁筆記$/],
  [/\/handout$/, "button", /^(編輯|新增一節|Edit|Add a section)$/],
  // Recordings go to the one course there is.
  [/^\/record\?/, "select"],
];

function apply() {
  for (const [page, selector, name] of off) {
    if (!page.test(address())) continue;
    for (const node of document.querySelectorAll<HTMLButtonElement>(selector)) {
      const label = node.ariaLabel ?? node.textContent ?? "";
      if (node.disabled || (name && !name.test(label.trim()))) continue;
      node.disabled = true;
      node.title = HINT;
    }
  }
}

export function limit(root: HTMLElement) {
  new MutationObserver(apply).observe(root, {
    childList: true,
    subtree: true,
    attributeFilter: ["disabled"],
  });
}
