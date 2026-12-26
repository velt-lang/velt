// The Node twin of tests/golden/lang/error_print_cause.velt; its .out is what Node 22 prints for errors whose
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
class Node extends Error {
  next = null;
}
class Own extends Error {
  cause;
  constructor(message, cause) {
    super(message);
    this.cause = cause;
  }
}

print(first(new Error("out", { cause: first(new TypeError("in")) })));
print(first(new Error("out", { cause: "s" })));
print(first(new Error("out", { cause: { a: 1 } })));
print(first(new Error("out", { cause: null })));
print(first(new Error("out", { cause: first(new Coded("in")) })));
print(first(new Error("1", { cause: first(new Error("2", { cause: first(new Error("3", { cause: first(new Error("4", { cause: 5 })) })) })) })));
print({ a: { b: { c: first(new Error("deep", { cause: 1 })) } } });
print(first(new Own("own", "field")));

print(first(new AggregateError([first(new Error("a")), first(new Coded("b"))], "all")));
print(first(new AggregateError([], "none")));
print(first(new AggregateError([1, "two"], "both", { cause: "c" })));
print({ x: { y: first(new AggregateError([{ z: 1 }], "nested")) } });

const n = first(new Node("cyc"));
n.next = n;
print(n);
n.next = null;
const o = { n: 1, e: null };
o.e = first(new Error("self", { cause: o }));
print(o);
print([o.e]);
o.e = null;

class Wrapped extends Error {
  step = 1;
  constructor(message, cause) {
    super(message, { cause });
  }
}
print(first(new Error("none", {})), first(new Wrapped("w", first(new Error("in")))));
const options = {};
print(first(new TypeError("t", options)), first(new TypeError("t")));

try {
  try {
    throw first(new Coded("first"));
  } catch (e) {
    throw first(new Wrapped("second", e));
  }
} catch (e) {
  print(e);
}

class Getter extends Error {
  get cause() {
    return "read";
  }
}
print(first(new Getter("g")), new Getter("g").cause);

// Assigned to an error made without one it is a property like any other.
const later = first(new Coded("later"));
later.cause = first(new Error("why"));
print(later);
const again = first(new Error("again", { cause: 1 }));
again.cause = 2;
print(again);
