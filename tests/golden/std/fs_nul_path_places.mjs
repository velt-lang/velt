// A 0 anywhere in a path is Node's `ERR_INVALID_ARG_VALUE`, whatever stands around it: first, last,
// alone, after characters outside ASCII, past what a string holds in itself; the message shows the
// path as `util.inspect` does, its quotes chosen by those in it. `existsSync` is false.
import { existsSync, readFileSync } from "node:fs";

const long = "a/folder/with/a/name/longer/than/a/string/holds/in/itself";
const paths = ["\0ab", "a\0b", "ab\0", "\0", "é漢😀\0", `${long}\0`, `\0${long}`, "it's\0", "\"it's\"\0", "`\"'\0"];
for (const path of paths) {
  try {
    readFileSync(path);
    console.log("no error");
  } catch (e) {
    console.log(e.name, e.message, existsSync(path));
  }
}
// None in these: the system looks for them.
for (const path of ["no/such/é漢😀", `${long}/no/such/file`]) {
  try {
    readFileSync(path);
  } catch (e) {
    console.log(e.message.split(",")[0]);
  }
}
