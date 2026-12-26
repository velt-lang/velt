// The Node twin of tests/golden/lang/error_print.velt; its .out is what Node 22 prints for errors whose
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
class Named extends Error {
  constructor(message) {
    super(message);
    this.name = "Named!";
  }
}
class AppError extends Error {
  constructor(message) {
    super(message);
    this.name = "AppError";
  }
}
class Two extends TypeError {
  a = 1;
  b = "s";
  o = { k: [1, 2] };
}
class Hidden extends Error {
  #secret = 2;
  get twice() {
    return this.#secret * 2;
  }
}

print(first(new Error("boom")));
print(first(new TypeError("x")), first(new RangeError("r")), 3);
print(first(new MyError("x")));
print(first(new Coded("boom")));
print(first(new Named("n")));
print(first(new AppError("a")));
print(first(new Two("t")));
print(first(new Hidden("h")));
print(first(new Error("")), first(new Error()), first(new MyError("")), first(new Coded("")));
print(first(new Error("it's \"q\", { a: [1], b }")));

// In a value.
print({ e: first(new Error("boom")), n: 1 });
print({ e: first(new Coded("it's { a: 1, b }")), n: 1 });
print([first(new Error("a")), first(new MyError("b"))]);
print(new Map([["k", first(new Error("m"))]]));
print(new Set([first(new Coded("m"))]));

// Past the depth limit: the first line of one with nothing else, else its class.
print({ a: { b: { c: first(new Error("d")) } } });
print({ a: { b: { c: first(new Coded("d")) } } });
print({ a: { b: { c: { d: first(new Error("d")) } } } });
print({ a: { b: first(new Two("t")) } });

// Keys its class lacks, and a name or a stack assigned later.
print(first(Object.assign(new Error("m"), { code: "E", n: null })));
const late = new Error("late");
late.name = "Late";
print(first(late));
const x = new Coded("x");
x.name = "TypeError";
print(first(x));

// As a value of any type, and caught.
const held = first(new Coded("held"));
print(held);
try {
  throw first(new MyError("caught"));
} catch (e) {
  print(e);
  print({ e });
}
