// Node twin of loop_source_assigned.velt.
function keysOf(r) {
  for (const k in r) {
    console.log(k, r === undefined);
    r = undefined;
  }
  for (const k in r) console.log("never", k);
}
keysOf({ x: "1", y: "2" });
keysOf(undefined);

function fields(o) {
  for (const k in o) {
    console.log(k, o);
    o = null;
  }
}
fields({ a: 1, b: 2 });
fields(null);

function closure() {
  let r = { a: 1 };
  const clear = () => {
    r = null;
  };
  r = { b: 2, c: 3 };
  for (const k in r) {
    clear();
    console.log(k);
  }
}
closure();

function array() {
  let xs = [1, 2];
  for (const x of xs) {
    if (x < 3) xs?.push(x + 2);
    if (x === 2) xs = null;
    console.log(x);
  }
  xs = [3, 4];
  for (const x of xs.map((v) => v * 2)) {
    xs = null;
    console.log(x);
  }
  let m = new Map([["a", 1], ["b", 2]]);
  for (const [k, v] of m) {
    m = null;
    console.log(k, v);
  }
  let r = { a: 1, b: 2 };
  for (const [k, v] of Object.entries(r)) {
    r = null;
    console.log(k, v);
  }
}
array();

function union(v) {
  if (typeof v !== "string") {
    for (const x of v) {
      console.log(x + 1);
      v = "s";
    }
  }
  console.log(v);
}
union([1, 2]);

class Holder {
  r = { a: 1, b: 2 };
  xs = [1, 2];
  u = { a: 1, b: 2 };
  run() {
    if (this.r) {
      for (const k in this.r) {
        this.r = null;
        console.log(k);
      }
    }
    if (this.xs) {
      for (const x of this.xs) {
        this.xs = null;
        console.log(x);
      }
    }
    for (const k in this.u) {
      this.u = { z: 1 };
      console.log(k);
    }
  }
}
new Holder().run();

let state = { a: 1, b: 2 };
let list = [1, 2];
function drop() {
  state = null;
}
function module() {
  for (const k in state) {
    drop();
    console.log(k);
  }
  if (list !== null) {
    for (const x of list) {
      list = null;
      console.log(x);
    }
  }
}
module();

function labels() {
  let r = { a: 1, b: 2, c: 3 };
  outer: for (const k in r) {
    for (const j in r) {
      r = null;
      if (j === "b") continue outer;
      console.log(k, j);
    }
  }
  let xs = [1, 2, 3];
  all: for (const x of xs) {
    for (;;) {
      xs = null;
      if (x === 2) break all;
      console.log(x);
      continue all;
    }
  }
}
labels();

function dynamic() {
  let u = { a: 1, b: 2 };
  for (const k in u) {
    u = { z: 3 };
    console.log(k);
  }
  let v = { a: 1, b: 2 };
  if (typeof v === "object" && v !== null) {
    for (const k in v) {
      v = null;
      console.log(k);
    }
  }
}
dynamic();

async function waits() {
  let xs = [1, 2];
  for (const x of xs) {
    await Promise.resolve();
    xs = null;
    console.log(x);
  }
  let ps = [Promise.resolve(1), Promise.resolve(2)];
  for await (const x of ps) {
    ps = null;
    console.log(x);
  }
}
await waits();
