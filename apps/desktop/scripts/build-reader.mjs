// Builds the read-only web reader the desktop app exports courses with (docs/desktop.md, Export):
//   node apps/desktop/scripts/build-reader.mjs [output folder]
// Its address is not known yet, so a placeholder stands in for the base path; the app replaces it (server/marginalia/site_export.py).
// `files.json` lists what belongs to it; nothing else that may be in the folder is ever exported.
import { spawnSync } from "node:child_process";
import { readdirSync, writeFileSync } from "node:fs";
import { join, relative, resolve, sep } from "node:path";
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
if (result.status) process.exit(result.status);
if (result.signal) throw new Error(`the build was ended by ${result.signal}`);
const files = readdirSync(out, { recursive: true, withFileTypes: true })
  .filter((entry) => entry.isFile())
  .map((entry) => relative(out, join(entry.parentPath, entry.name)).split(sep).join("/"))
  .sort();
writeFileSync(join(out, "files.json"), `${JSON.stringify({ files }, null, 2)}\n`);
