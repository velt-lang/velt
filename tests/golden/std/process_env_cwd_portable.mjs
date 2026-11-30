// Node's run of process_env_cwd_portable.velt: velt/process's `setEnv` / `removeEnv` / `envAll()`
// are `process.env.NAME = value`, `delete process.env.NAME` and a copy of `process.env`; `cwd` and
// `chdir` are `process.cwd()` and `process.chdir()`.
import { mkdirSync, rmSync, writeFileSync } from "node:fs";

const envAll = () => ({ ...process.env });

function refused(p, start) {
  try {
    process.chdir(p);
    console.log("no error", process.cwd() === start);
  } catch (e) {
    console.log(e.code, e.message.startsWith(`${e.code}: `), e.message.endsWith(`, chdir '${start}' -> '${p}'`));
    console.log(process.cwd() === start);
  }
}
const ours = (env) => Object.keys(env).filter((k) => k.startsWith("VELT_PORTABLE_"));

console.log(process.env.VELT_PORTABLE_A ?? "unset");
process.env.VELT_PORTABLE_A = "värde=1";
process.env.VELT_PORTABLE_B = "two words";
console.log(process.env.VELT_PORTABLE_A, process.env.VELT_PORTABLE_B);
const before = envAll();
console.log(ours(before), before["VELT_PORTABLE_A"]);
process.env.VELT_PORTABLE_A = "second";
process.env.VELT_PORTABLE_C = "";
console.log(process.env.VELT_PORTABLE_A, process.env.VELT_PORTABLE_C === "");
console.log(envAll()["VELT_PORTABLE_C"] === "", ours(before));
delete process.env.VELT_PORTABLE_A;
delete process.env.VELT_PORTABLE_NEVER_SET;
console.log(process.env.VELT_PORTABLE_A ?? "unset", ours(envAll()));
delete process.env.VELT_PORTABLE_B;
delete process.env.VELT_PORTABLE_C;
console.log(ours(envAll()));

const start = process.cwd();
const name = `velt-cwd-portable-${Date.now()}`;
mkdirSync(name);
process.chdir(name);
const inside = process.cwd();
console.log(inside !== start, inside.endsWith(name));
process.chdir("..");
console.log(process.cwd() === start);
process.chdir(`${name}/../${name}/./`);
console.log(process.cwd() === inside);
process.chdir(inside);
console.log(process.cwd() === inside);
process.chdir(start);
writeFileSync(`${name}/file`, "x");
refused(`missing-${name}/../${name}`, start);
refused(`${name}/file/..`, start);
refused("", start);
rmSync(name, { recursive: true });
try {
  process.chdir(name);
  console.log("no error");
} catch (e) {
  console.log(e.code);
  console.log(e.message.startsWith(`ENOENT: no such file or directory, chdir '${start}' -> `));
  console.log(e.message.endsWith(` -> '${name}'`));
}
console.log(process.cwd() === start);
