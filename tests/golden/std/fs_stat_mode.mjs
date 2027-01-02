// The twin of fs_stat_mode.velt, whose expected output is this program's.
import {
  chmodSync,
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

const dir = "velt_fs_stat_mode_node_tmp";
if (existsSync(dir)) {
  rmSync(dir, { recursive: true });
}
mkdirSync(dir);
const file = `${dir}/file`;
writeFileSync(file, "abc");
symlinkSync("file", `${dir}/link`);
symlinkSync("nowhere", `${dir}/dangling`);

for (const mode of [0o644, 0o600, 0o755, 0o444, 0o640, 0o4751, 0]) {
  chmodSync(file, mode);
  const s = statSync(file);
  console.log(s.mode.toString(8), (s.mode & 0o777).toString(8), s.isFile(), s.isDirectory());
  console.log((await stat(file)).mode == s.mode, lstatSync(file).mode == s.mode);
  console.log(statSync(`${dir}/link`).mode == s.mode);
}

chmodSync(file, 0o640);
const fd = openSync(file, "r");
console.log("fstatSync", fstatSync(fd).mode.toString(8));
closeSync(fd);
const reader = await open(file);
console.log("openedStats", (await reader.stat()).mode.toString(8));
await reader.close();

for (const mode of [0o755, 0o700, 0o1777]) {
  chmodSync(dir, mode);
  const s = await stat(dir);
  console.log("folder", s.mode.toString(8), s.isFile(), s.isDirectory(), s.isSymbolicLink());
}

for (const name of ["link", "dangling"]) {
  const s = await lstat(`${dir}/${name}`);
  console.log(name, (s.mode & 0o170000).toString(8), s.isFile(), s.isSymbolicLink());
}
const device = statSync("/dev/null");
console.log("device", device.mode.toString(8), device.isFile(), device.isDirectory());

const mode = statSync(file).mode;
console.log(mode / 1000, typeof mode);
rmSync(dir, { recursive: true });
