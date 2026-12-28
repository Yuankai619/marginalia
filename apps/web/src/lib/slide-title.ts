type Slide = { index: number; title: string };

/** The slide's own title; empty when it has none and rendering put its page number there (slides.py). */
export const slideTitle = ({ index, title }: Slide) =>
  title === `第 ${index} 頁` ? "" : title;

/** 「第 3 頁 排程」, or just the page number. */
export const slideName = (slide: Slide) =>
  [`第 ${slide.index} 頁`, slideTitle(slide)].filter(Boolean).join(" ");
