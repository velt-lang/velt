// The Node twin of tests/golden/lang/error_print_formats.velt; its .out is what Node 22 prints for errors whose
// stack is its first line alone, without the brackets Node puts around such a stack (`print`).
import { format } from "node:util";

// How the printed first lines of the errors made so far end, and whether one made since the last
// print has no message (its text may also be that of an error cut at the depth limit).
const ends = new Set();
let bare = false;
const first = (e) => {
  e.stack = e.message === "" ? e.name : `${e.name}: ${e.message}`;
  if (e.message === "") {
    bare = true;
  } else {
    ends.add(`: ${e.message}`.replace(/[.*+?^${}()|[\]\\]/g, "\\$&").replaceAll("\n", "\n *"));
  }
  return e;
};
const print = (...args) => {
  const all = [...ends, ...(bare ? [""] : [])].join("|");
  const brackets = new RegExp(String.raw`\[([\w!]+(?: \[\w+\])?(?:${all}))\]`, "g");
  bare = false;
  console.log(all === "" ? format(...args) : format(...args).replace(brackets, "$1"));
};

class MyError extends Error {}
class Coded extends Error {
  code = 7;
}

print("%o", first(new Error("boom")));
print("%o", first(new Coded("boom")));
print("%o", first(new Error("out", { cause: "c" })));
print("%O|%O", first(new Error("boom")), first(new Coded("boom")));
print("%s|%s", first(new Error("boom")), first(new Coded("boom")));
print("%s|%s", first(new MyError("boom")), 1);
print("%j", first(new Coded("j")));
print("rest", first(new Coded("boom")));
print("%s", { e: first(new Coded("in")) });
print(`${new Coded("text")}`, String(new MyError("s")), "" + new TypeError("t"));
