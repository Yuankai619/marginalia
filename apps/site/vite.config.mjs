import { fileURLToPath } from "node:url";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

const here = (path) => fileURLToPath(new URL(path, import.meta.url));
const web = here("../web/src/");

/**
 * The demo is the web app's own pages. Only what reaches outside the page is swapped for a stand-in: the API, the
 * microphone, the address bar. Heavy parts of the note renderer that the demo's notes do not use stay out too.
 */
const files = {
  "components/agent/ModelMenu.tsx": "demo/missing.tsx",
  "components/course/ImportZone.tsx": "demo/missing.tsx",
  "components/ui/menu.tsx": "demo/menu.tsx",
  "lib/assets.ts": "demo/assets.ts",
  "lib/data.ts": "demo/data.ts",
  "lib/session.ts": "demo/session.ts",
  "lib/video.ts": "demo/video.ts",
  "recordings/Edits.tsx": "demo/edits.tsx",
  "recordings/api.ts": "demo/recordings.ts",
  "recordings/capture.ts": "demo/recordings.ts",
  "recordings/spool.ts": "demo/recordings.ts",
  "components/notes/Mermaid.tsx": "demo/stubs.tsx",
};
/** These see a course they cannot change. */
const readers = [
  "components/course/AlignmentView.tsx",
  "components/exam/ExamList.tsx",
  "components/exam/Handout.tsx",
].map((file) => web + file);
const packages = {
  "react-router-dom": "demo/router.tsx",
  sonner: "demo/toast.tsx",
  "remark-gfm": "demo/tables.ts",
  "@base-ui/react/button": "demo/primitives.tsx",
  "@base-ui/react/dialog": "demo/primitives.tsx",
  "@base-ui/react/menu": "demo/primitives.tsx",
  "@base-ui/react/popover": "demo/primitives.tsx",
  "@base-ui/react/tooltip": "demo/primitives.tsx",
  "rehype-katex": "demo/stubs.tsx",
  "rehype-raw": "demo/stubs.tsx",
  "remark-math": "demo/stubs.tsx",
  "katex/dist/katex.min.css": "demo/empty.css",
};

const changes = [
  // The note editor adds its styles in a <style>, which the site's CSP refuses. It has another way for shadow roots.
  [
    "style-mod.js",
    "!root.head && root.adoptedStyleSheets",
    "root.adoptedStyleSheets",
  ],
];

const standIns = {
  name: "marginalia-demo-stand-ins",
  enforce: "pre",
  async resolveId(id, importer, options) {
    if (packages[id]) return here(packages[id]);
    if (!importer || !/^[@./]/.test(id)) return;
    const found = await this.resolve(id, importer, {
      ...options,
      skipSelf: true,
    });
    const file = found?.id.startsWith(web) && found.id.slice(web.length);
    const own =
      file === "lib/data.ts" && readers.includes(importer)
        ? "demo/read-only.ts"
        : files[file];
    // A stand-in may still use the file it replaces.
    return own && importer !== here(own) ? here(own) : found;
  },
  transform(code, id) {
    const change = changes.find(([file]) => id.endsWith(file));
    if (!change) return;
    const next = code.replace(change[1], change[2]);
    if (next === code) throw new Error(`${change[0]} reads differently now`);
    return next;
  },
};

export default defineConfig({
  root: here("demo"),
  base: "/marginalia/demo/",
  plugins: [standIns, react(), tailwindcss()],
  resolve: {
    alias: [
      { find: "@", replacement: web.slice(0, -1) },
      // The landing page already has the font.
      {
        find: "@fontsource-variable/geist",
        replacement: here("demo/empty.css"),
      },
      // Preact, for a fifth of React's size. The app itself runs on React.
      ...[
        ["react/jsx-runtime", "preact/jsx-runtime"],
        ["react-dom/client", "preact/compat/client"],
        ["react-dom", "preact/compat"],
        ["react", "preact/compat"],
      ].map(([find, to]) => ({
        find: new RegExp(`^${find}$`),
        replacement: fileURLToPath(import.meta.resolve(to)),
      })),
    ],
    dedupe: ["lucide-react"],
  },
  // What the app remembers in the browser lasts as long as the frame it runs in.
  define: {
    localStorage: "window.demoStorage",
    sessionStorage: "window.demoSession",
    // Answers to a mock exam then stay in the browser, and demo/data.ts covers the rest.
    "import.meta.env.VITE_MARGINALIA_MODE": '"static"',
  },
  build: {
    outDir: here("dist/demo"),
    emptyOutDir: true,
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
    reportCompressedSize: false,
    rollupOptions: {
      output: {
        // One file for the icons, not one for each.
        manualChunks: (id) =>
          id.includes("lucide-react") ? "icons" : undefined,
      },
    },
  },
});
