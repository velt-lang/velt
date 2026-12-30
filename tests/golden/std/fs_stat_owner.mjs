// The twin of fs_stat_owner.velt, whose expected output is this program's.
import { spawnSync } from "node:child_process";
import {
  closeSync,
  existsSync,
  fstatSync,
  lstatSync,
  mkdirSync,
  openSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { lstat, open, stat } from "node:fs/promises";

function listed(path) {
  const parts = String(spawnSync("ls", ["-ldn", path]).stdout).trim().split(/\s+/);
  return `${parts[2]} ${parts[3]}`;
}

function owners(s) {
  return `${s.uid} ${s.gid}`;
}

const dir = "velt_fs_stat_owner_node_tmp";
if (existsSync(dir)) {
  rmSync(dir, { recursive: true });
}
mkdirSync(dir);
const file = `${dir}/file`;
const link = `${dir}/link`;
writeFileSync(file, "abc");
symlinkSync("file", link);

const given = spawnSync("chown", ["70001:70002", file]).status == 0;
console.log("given", !given || owners(statSync(file)) == "70001 70002");
for (const path of [file, dir]) {
  console.log("statSync", owners(statSync(path)) == listed(path));
  console.log("stat", owners(await stat(path)) == listed(path));
}
console.log("lstatSync", owners(lstatSync(link)) == listed(link));
console.log("lstat", owners(await lstat(link)) == listed(link));
console.log("through the link", owners(statSync(link)) == listed(file));
const fd = openSync(file, "r");
console.log("fstatSync", owners(fstatSync(fd)) == listed(file));
closeSync(fd);
const reader = await open(file);
console.log("openedStats", owners(await reader.stat()) == listed(file));
await reader.close();

const root = statSync("/");
console.log("/", root.uid, root.gid, typeof root.uid, typeof root.gid);
rmSync(dir, { recursive: true });
