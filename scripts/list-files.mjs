// Lists what a prebuilt reader consists of:  node scripts/list-files.mjs <folder>
// Run it right after the build. Exports copy only the files named in `files.json` (server/marginalia/reader.py).
import { readdirSync, rmSync, writeFileSync } from "node:fs";
import { join, relative, sep } from "node:path";

const folder = process.argv[2];
if (!folder) throw new Error("usage: list-files.mjs <folder>");
const list = join(folder, "files.json");
rmSync(list, { force: true });
const files = readdirSync(folder, { recursive: true, withFileTypes: true })
  .filter((entry) => entry.isFile())
  .map((entry) => relative(folder, join(entry.parentPath, entry.name)).split(sep).join("/"))
  .sort();
writeFileSync(list, `${JSON.stringify({ files }, null, 2)}\n`);
