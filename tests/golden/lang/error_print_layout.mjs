// The Node twin of tests/golden/lang/error_print_layout.velt; its .out is what Node 22 prints for errors whose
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
class Wide extends Error {
  alpha = "x".repeat(40);
  beta = "y".repeat(40);
}

print(first(new Wide("boom")));
print({ e: first(new Wide("boom")), n: 1 });
print([first(new Error("a".repeat(50))), first(new Error("b".repeat(50)))]);
print(first(new Error("a\nb")));
print(first(new Coded("a\nb")));
print({ e: first(new Error("a\nb")) });
print([first(new Error("a\n  b")), 1]);
print({ x: { e: first(new Coded("a\nb")) } });
print(first(new Error("o", { cause: first(new Error("a\nb")) })));
print(first(new Error("o", { cause: first(new Coded("a\nb")) })));
print(first(new Error("é\n日本", { cause: "ü" })));
print([1, 2, 3, 4, 5, 6, 7].map((i) => first(new Error(`e${i}`))));
print([1, 2, 3, 4, 5, 6, 7].map((i) => first(new Coded(`e${i}`))));
