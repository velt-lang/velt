// The same program for Node 22, which has no `using`: each is written out as it is defined.
class Suppressed extends Error {
  constructor(error, suppressed) {
    super("An error was suppressed during disposal.");
    this.name = "SuppressedError";
    this.error = error;
    this.suppressed = suppressed;
  }
}
function using_(x, body) {
  let failed = false, error, out;
  try {
    out = body(x);
  } catch (e) {
    failed = true;
    error = e;
  }
  try {
    x[Symbol.dispose]();
  } catch (e) {
    throw failed ? new Suppressed(e, error) : e;
  }
  if (failed) throw error;
  return out;
}
class Res {
  closed = false;
  constructor(name) {
    this.name = name;
  }
  [Symbol.dispose]() {
    console.log(`  ${this.name} is closed${this.closed ? " again" : ""}`);
    this.closed = true;
  }
}
class Failing {
  tries = 0;
  [Symbol.dispose]() {
    this.tries++;
    throw new Error("from the dispose");
  }
}
class Door {
  open = true;
  shown = () => "a door";
  [Symbol.dispose]() {
    console.log("  the door shuts");
    this.open = false;
  }
}
const held = [new Res("kept in an array")];
using_(held[0], () => {});
console.log("after the block", held[0].closed);
held.length = 0;
console.log("the holder let go");
const a = new Res("held twice");
const b = { r: a };
using_(a, () => {});
console.log(a.closed, b.r.closed, a === b.r);
let f = new Failing();
try {
  using_(f, () => {});
} catch (e) {
  console.log(e.message, f.tries);
}
f = new Failing();
try {
  using_(f, () => {
    throw new Error("from the block");
  });
} catch (e) {
  console.log(e.name, e.error.message, "over", e.suppressed.message, f.tries);
}
const door = new Door();
using_(door, (x) => console.log(x.shown()));
console.log(door.open);
const r = new Res("in a task");
let said;
try {
  await null;
  said = `${r.name}: ${r.closed}`;
} finally {
  r[Symbol.dispose]();
}
console.log(said);
const never = new Res("last drop");
console.log("before its end", never.closed);
console.log("end");
