// Parts of the app that need the server or a model. Where people would look for them, a line says what they are for.
import { useT } from "@/lib/i18n";
import { address } from "./router";

export const ImportZone = () => (
  <p className="rounded-[10px] border border-dashed border-border px-4 py-3 text-[0.8125rem]">
    安裝後，可以在這裡加入投影片和錄影，再產生筆記。示範的課程已經整理好了。
  </p>
);

export function ModelMenu() {
  // Only the exam pages come in English.
  const english = useT().lang === "en" && address().includes("/exam/");
  return (
    <span className="px-2 text-[0.78125rem]">
      {english ? "Demo, no model is called" : "示範，不呼叫模型"}
    </span>
  );
}
