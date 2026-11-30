// Node's run of process_chdir_symlinks.velt.
import { existsSync, mkdirSync, rmSync, symlinkSync, writeFileSync } from "node:fs";

const start = process.cwd();
const root = `velt-chdir-links-${Date.now()}`;
mkdirSync(`${root}/other/deep`, { recursive: true });
writeFileSync(`${root}/other/marker_other`, "x");
mkdirSync(`${root}/pd`);
symlinkSync("other/deep", `${root}/link`);
process.chdir(root);
const top = process.cwd();

process.chdir("link/..");
console.log(existsSync("marker_other"), existsSync("pd"));
process.chdir(top);
process.chdir("link");
process.chdir("..");
console.log(existsSync("marker_other"), existsSync("pd"));
process.chdir(top);
process.chdir("link");
process.chdir("../deep");
console.log(existsSync("../marker_other"), existsSync("../../pd"));
process.chdir(top);
try {
  process.chdir("link/../missing");
  console.log("no error");
} catch (e) {
  console.log(e.code, process.cwd() === top);
}

process.chdir(start);
rmSync(root, { recursive: true });
console.log(process.cwd() === start);
