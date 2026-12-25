// A value put into an array, an object, a tuple or a call is still there in the `catch` and the
// `finally` when a later part throws, though it is assigned anew or goes away afterwards (#5762).
const long = (s) => "long text on the heap for " + s;
const bad = (s) => {
  throw new Error(s);
};
const message = (e) => e.message;
const add = (list, a, b) => list.push(a, b);
const plus = (a, b = bad("default")) => a + b;

class Pair {
  constructor(a, b) {
    this.a = a;
    this.b = b;
  }
}
class Half extends Pair {
  constructor(a) {
    super(a, bad("super"));
  }
}

function array() {
  let b = long("array");
  try {
    const xs = [b, bad("1")];
    b = "new";
    console.log(xs);
  } catch (e) {
    console.log(message(e), b);
  }
}

function object() {
  let b = long("object");
  try {
    const o = { p: { r: b }, q: [b, bad("2")] };
    b = "new";
    console.log(o);
  } catch (e) {
    console.log(message(e), b);
  }
}

function tuple() {
  let b = long("tuple");
  try {
    const t = [b, 1, bad("3")];
    b = "new";
    console.log(t);
  } catch (e) {
    console.log(message(e), b);
  }
}

function spread() {
  let b = long("spread");
  try {
    const xs = [b, ...[bad("4")]];
    b = "new";
    console.log(xs);
  } catch (e) {
    console.log(message(e), b);
  }
}

function call() {
  let b = long("call");
  const list = [];
  try {
    add(list, b, "fine");
    add(list, b, bad("5"));
    b = "new";
  } catch (e) {
    console.log(message(e), b, list);
  }
  try {
    const s = plus(b);
    b = "new";
    console.log(s);
  } catch (e) {
    console.log(message(e), b);
  }
}

function construct() {
  let b = long("new");
  try {
    const p = new Pair(b, bad("6"));
    b = "new";
    console.log(p.a);
  } catch (e) {
    console.log(message(e), b);
  }
  try {
    const p = new Half(b);
    b = "new";
    console.log(p.a);
  } catch (e) {
    console.log(message(e), b);
  }
}

function collections() {
  let b = long("map");
  try {
    const m = new Map([["a", b], ["b", bad("7")]]);
    b = "new";
    console.log(m.size);
  } catch (e) {
    console.log(message(e), b);
  }
}

function text() {
  let b = long("template");
  try {
    const s = `${b}, ${bad("8")}`;
    b = "new";
    console.log(s);
  } catch (e) {
    console.log(message(e), b);
  }
}

// Nothing assigns `b`: the `return` is its last use where nothing throws.
function returned() {
  const b = long("return");
  try {
    return [b, bad("9")];
  } catch (e) {
    console.log(message(e), b);
  } finally {
    console.log("finally", b);
  }
  return 0;
}

function throughFinally() {
  let b = long("finally");
  try {
    const xs = [b, bad("10")];
    b = "new";
    console.log(xs);
  } finally {
    console.log(b);
  }
}

function loop() {
  let b = long("loop");
  for (let i = 0; i < 3; i++) {
    try {
      const xs = [b, i === 1 ? "one" : bad("11")];
      b = long("round " + i);
      console.log(xs);
    } catch (e) {
      console.log(message(e), b);
    }
  }
}

function swapped() {
  let a = long("a");
  let b = long("b");
  try {
    [a, b] = [b, bad("12")];
  } catch (e) {
    console.log(message(e), a, b);
  }
}

function fields() {
  let o = { list: [long("list")], part: { s: long("part") } };
  try {
    const other = { x: o.list, y: o.part, z: bad("13") };
    o = { list: [], part: { s: "" } };
    console.log(other);
  } catch (e) {
    o.list.push(message(e));
    console.log(o);
  }
}

function functions() {
  let n = 0;
  let next = () => long("call " + n++);
  try {
    const fs = [next, ((s) => () => s)(bad("14"))];
    next = () => "new";
    console.log(fs.length);
  } catch (e) {
    console.log(message(e), next(), next());
  }
}

// A `try` inside a later part has its own `catch`; what is thrown there doesn't leave the array.
function nested() {
  let b = long("nested");
  try {
    const xs = [
      b,
      (() => {
        try {
          return bad("15");
        } catch (e) {
          return message(e) + b.length;
        }
      })(),
      bad("16"),
    ];
    b = "new";
    console.log(xs);
  } catch (e) {
    try {
      const ys = [b, bad(message(e) + ", 17")];
      b = "newer";
      console.log(ys);
    } catch (e2) {
      console.log(message(e2), b);
    }
  }
}

function* yielded() {
  let b = long("yield");
  try {
    yield [b, bad("18")];
    b = "new";
  } catch (e) {
    yield [message(e), b];
  }
}

array();
object();
tuple();
spread();
call();
construct();
collections();
text();
console.log(returned());
try {
  throughFinally();
} catch (e) {
  console.log(message(e));
}
loop();
swapped();
fields();
functions();
nested();
for (const x of yielded()) console.log(x);

let top = long("module");
try {
  const xs = { a: top, b: bad("19") };
  top = "new";
  console.log(xs);
} catch (e) {
  console.log(message(e), top);
}
