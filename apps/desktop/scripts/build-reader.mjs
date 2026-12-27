// Builds the read-only web reader the desktop app exports courses with (docs/desktop.md, Export):
//   node apps/desktop/scripts/build-reader.mjs [output folder]
// Its address is not known yet, so a placeholder stands in for the base path; the app replaces it (src/export.rs).
import { spawnSync } from "node:child_process";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

const web = fileURLToPath(new URL("../../web/", import.meta.url));
const out = resolve(process.argv[2] ?? `${web}dist-reader`);
const result = spawnSync("pnpm", ["exec", "vite", "build", "--outDir", out, "--emptyOutDir"], {
  cwd: web,
  stdio: "inherit",
  shell: process.platform === "win32",
  env: { ...process.env, VITE_MARGINALIA_MODE: "static", VITE_BASE_PATH: "/__marginalia_base__/" },
});
if (result.error) throw result.error;
process.exit(result.status ?? 1);
