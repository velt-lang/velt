// The Node twin of tests/golden/std/fs_empty_path.velt: Node's names for the same calls on "".
// Velt's `removeSync` is `rmSync`, `readDirEntriesSync` is `readdirSync` with types, and `exists`
// is `existsSync` (Node has no async one).
import * as fs from "node:fs";

// The message as Node prints it on Linux: on Windows it names the path absolute, with `\`.
const portable = (m) => m.split(`${process.cwd()}\\`).join("").split("\\").join("/");

function attempt(what, f) {
  try {
    f();
    console.log(what, "no error");
  } catch (e) {
    console.log(what, e.code, portable(e.message));
  }
}

async function attemptAsync(what, f) {
  try {
    await f();
    console.log(what, "no error");
  } catch (e) {
    console.log(what, e.code, portable(e.message));
  }
}

const keep = "velt_fs_empty_path_keep.txt";
fs.writeFileSync(keep, "kept");
attempt("readFileSync", () => fs.readFileSync("", "utf8"));
attempt("readFileBytesSync", () => fs.readFileSync(""));
attempt("writeFileSync", () => fs.writeFileSync("", "x"));
attempt("appendFileSync", () => fs.appendFileSync("", "x"));
attempt("statSync", () => fs.statSync(""));
attempt("lstatSync", () => fs.lstatSync(""));
console.log("existsSync", fs.existsSync(""));
attempt("readDirSync", () => fs.readdirSync(""));
attempt("readDirEntriesSync", () => fs.readdirSync("", { withFileTypes: true }));
attempt("mkdirSync", () => fs.mkdirSync(""));
attempt("removeSync", () => fs.rmSync(""));
attempt("removeSync recursive", () => fs.rmSync("", { recursive: true }));
attempt("renameSync from", () => fs.renameSync("", "velt_fs_empty_path_x.txt"));
attempt("renameSync to", () => fs.renameSync(keep, ""));
attempt("copyFileSync from", () => fs.copyFileSync("", "velt_fs_empty_path_x.txt"));
attempt("copyFileSync to", () => fs.copyFileSync(keep, ""));
attempt("readlinkSync", () => fs.readlinkSync(""));
await attemptAsync("readFile", () => fs.promises.readFile("", "utf8"));
await attemptAsync("stat", () => fs.promises.stat(""));
await attemptAsync("readDir", () => fs.promises.readdir(""));
await attemptAsync("remove recursive", () => fs.promises.rm("", { recursive: true }));
console.log("exists", fs.existsSync(""));
console.log("kept", fs.existsSync(keep), fs.readFileSync(keep, "utf8"));
fs.rmSync(keep);
