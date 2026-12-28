import { useEffect } from "react";

/** The browser tab's title: the most specific part first, so tabs can be told apart. */
export function useTitle(...parts: (string | null | undefined | false)[]) {
  const title = [...parts.filter(Boolean), "Marginalia"].join(" - ");
  useEffect(() => {
    document.title = title;
  }, [title]);
}
