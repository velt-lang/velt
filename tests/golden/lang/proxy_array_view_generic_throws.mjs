// What a proxy's trap throws while a generic function reads or writes an array that is a view of the
// proxy, caught by a caller: for an array of numbers and one of a union, in a module's constant, in a
// class's field and through a second generic function, a closure and a task. The same functions are
// also given arrays that are never views (#7066).
let boom = false;

function traced(target) {
  return new Proxy(target, {
    get(o, k) {
      if (boom && k !== "length") {
        throw new RangeError(`get ${String(k)}`);
      }
      return o[k];
    },
    set(o, k, v) {
      if (boom) {
        throw new RangeError(`set ${String(k)}`);
      }
      o[k] = v;
      return true;
    },
  });
}

function first(xs) {
  return xs[0];
}

function put(xs, x) {
  xs[0] = x;
  return x;
}

function through(xs) {
  const inner = () => first(xs);
  return inner();
}

async function later(xs) {
  await null;
  return first(xs);
}

class Holder {
  constructor(xs) {
    this.xs = xs;
  }
  head() {
    return this.xs[0];
  }
}

class Begins {
  xs = traced([4.5]);
}

const floats = traced([1.5, 2]);
const either = traced([2.5, 3]);
const holder = new Holder(traced([3.5]));
const begins = new Begins();
const plain = ["a", "b"];

function show(name, f) {
  try {
    console.log(name, f());
  } catch (e) {
    console.log(name, e instanceof RangeError, e.message);
  }
}

async function all() {
  show("constant", () => first(floats));
  show("through", () => through(floats));
  show("write", () => put(floats, 5.5));
  show("union", () => (typeof either === "string" ? either : first(either)));
  show("field", () => holder.head());
  show("first value", () => first(begins.xs));
  show("no view", () => first(plain) + through(plain) + put(plain, "c") + new Holder(plain).head());
  try {
    console.log("task", await later(floats));
  } catch (e) {
    console.log("task", e instanceof RangeError, e.message);
  }
}

await all();
boom = true;
await all();
