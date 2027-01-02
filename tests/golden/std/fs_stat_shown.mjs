// The twin of fs_stat_shown.velt, whose expected output is this program's. Node's `Stats` has more fields:
// those Velt has are taken from it, in its order.
import { rmSync, Stats, statSync, writeFileSync } from "node:fs";

const FIELDS = ["mode", "uid", "gid", "size", "mtimeMs"];

function taken(of) {
  const own = Object.keys(of).filter((k) => FIELDS.includes(k));
  return Object.assign(Object.create(Stats.prototype), Object.fromEntries(own.map((k) => [k, of[k]])));
}

function same(text) {
  return text
    .replace(/("?mode"?: ?)\d+/, "$1M")
    .replace(/("?[ug]id"?: ?)\d+/g, "$1N")
    .replace(/("?mtimeMs"?: ?)[\d.]+/, "$1T");
}

const path = "velt_fs_stat_shown_node_tmp";
const file = "velt_fs_stat_shown_tmp";
writeFileSync(path, "abc");
const s = taken(statSync(path));
rmSync(path);
console.log(same(JSON.stringify(s)));
console.log(same(JSON.stringify({ file, stats: [s] }, null, 2)));
const back = JSON.parse(JSON.stringify(s));
console.log(back.mode == s.mode, back.size, back.mtimeMs == s.mtimeMs);
const { mode, size } = s;
console.log(mode == s.mode, size);
console.log(taken({ ...s, mode: 0o100644, uid: 501, gid: 20, mtimeMs: 1.5 }));
