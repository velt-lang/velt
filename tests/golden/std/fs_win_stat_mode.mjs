// The twin of fs_win_stat_mode.velt, for Windows.
import { execFileSync } from "node:child_process";
import { existsSync, lstatSync, mkdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { open, stat } from "node:fs/promises";

const dir = "velt_fs_win_stat_mode_node_tmp";
if (existsSync(dir)) {
  rmSync(dir, { recursive: true });
}
mkdirSync(`${dir}\\sub`, { recursive: true });
const file = `${dir}\\file`;
writeFileSync(file, "abc");
execFileSync("cmd", ["/c", "mklink", "/J", `${dir}\\link`, `${dir}\\sub`]);
for (const attribute of ["-R", "+R", "-R"]) {
  for (const name of ["file", "sub"]) {
    const path = `${dir}\\${name}`;
    execFileSync("attrib", [attribute, path]);
    const s = statSync(path);
    console.log(attribute, name, s.mode.toString(8), s.isFile(), s.isDirectory());
    console.log((await stat(path)).mode == s.mode, lstatSync(path).mode == s.mode);
  }
  const reader = await open(file);
  console.log("openedStats", (await reader.stat()).mode.toString(8));
  await reader.close();
}
const link = lstatSync(`${dir}\\link`);
console.log("link", link.mode.toString(8), link.isDirectory(), link.isSymbolicLink());
console.log("its folder", statSync(`${dir}\\link`).mode.toString(8));
rmSync(dir, { recursive: true });
