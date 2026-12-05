// Node's run of process_chdir_symlinks.velt.
import { existsSync, mkdirSync, rmSync, symlinkSync, writeFileSync } from "node:fs";

let top = "";
const here = () => {
  const c = process.cwd();
  return c === top ? "<T>" : c.startsWith(`${top}/`) ? `<T>/${c.slice(top.length + 1)}` : c;
};

function refused(p) {
  const before = process.cwd();
  try {
    process.chdir(p);
    console.log("no error", here());
  } catch (e) {
    console.log(e.code, e.message.endsWith(`, chdir '${before}' -> '${p}'`), process.cwd() === before);
  }
}

const start = process.cwd();
const root = `velt-chdir-links-${Date.now()}`;
mkdirSync(`${root}/other/deep`, { recursive: true });
writeFileSync(`${root}/other/marker_other`, "x");
mkdirSync(`${root}/pd`);
symlinkSync("other/deep", `${root}/link`);
process.chdir(root);
top = process.cwd();

process.chdir("link/..");
console.log(here(), existsSync("marker_other"), existsSync("pd"));
process.chdir(top);
process.chdir("link");
console.log(here());
process.chdir("..");
console.log(here(), existsSync("marker_other"), existsSync("pd"));
process.chdir(top);
process.chdir("link");
process.chdir("../deep");
console.log(here(), existsSync("../marker_other"), existsSync("../../pd"));
process.chdir("../../pd");
console.log(here());
process.chdir(top);
try {
  process.chdir("link/../missing");
  console.log("no error");
} catch (e) {
  console.log(e.code, here());
}
process.chdir("link/..");
for (let i = 0; i < 600; i++) {
  process.chdir("deep");
  process.chdir("..");
}
console.log(here());
process.chdir(top);
writeFileSync("pd/file", "x");
refused("missing/../pd");
refused("pd/file/..");
refused("");

process.chdir(start);
rmSync(root, { recursive: true });
console.log(process.cwd() === start);
