// Builds the read-only web reader the desktop app exports courses with (docs/desktop.md, Export):
//   node apps/desktop/scripts/build-reader.mjs [output folder]
// Its address is not known yet, so a placeholder stands in for the base path; the app replaces it (server/marginalia/reader.py).
// `files.json` lists what belongs to it; nothing else that may be in the folder is ever exported.
import { spawnSync } from "node:child_process";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

const web = fileURLToPath(new URL("../../web/", import.meta.url));
const out = resolve(process.argv[2] ?? `${web}dist-reader`);
const result = spawnSync("pnpm", ["exec", "vite", "build", "--outDir", out, "--emptyOutDir"], {
  cwd: web,
  stdio: "inherit",
  shell: process.platform === "win32",
  env: { ...process.env, VITE_MARGINALIA_MODE: "static", VITE_BASE_PATH: "/__MARGINALIA_BASE__/" },
});
if (result.error) throw result.error;
if (result.status) process.exit(result.status);
if (result.signal) throw new Error(`the build was ended by ${result.signal}`);
const list = fileURLToPath(new URL("../../../scripts/list-files.mjs", import.meta.url));
const listed = spawnSync(process.execPath, [list, out], { stdio: "inherit" });
if (listed.error) throw listed.error;
process.exitCode = listed.status ?? 1;
