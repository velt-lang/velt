"use strict";
// A generic async generator may meet a promise in the value it yields, whose rejection is as unknown
// as what a function called through `any` throws. Where that can't go (a generator given to a
// parameter whose type names no error), only the generator is left out of it: every `catch` around a
// call through `any` elsewhere takes its error, as in Node.
async function* items(xs) {
  for (const x of xs) {
    yield x;
  }
}
async function* take(from, n) {
  for await (const x of from) {
    yield x;
    if (--n <= 0) {
      return;
    }
  }
}
const api = {
  check: (k) => {
    if (k === 2) {
      throw new RangeError(`check ${k}`);
    }
    return `ok ${k}`;
  },
  load: async (k) => {
    await null;
    if (k === 2) {
      throw new TypeError(`load ${k}`);
    }
    return `loaded ${k}`;
  },
};
async function calls() {
  for (const k of [1, 2]) {
    try {
      console.log(api.check(k));
    }
    catch (e) {
      console.log("caught", String(e));
    }
    try {
      console.log(await api.load(k));
    }
    catch (e) {
      console.log("caught", String(e));
    }
    finally {
      console.log("done", k);
    }
  }
}
function nested() {
  return api.check(2);
}
async function main() {
  await calls();
  try {
    console.log(nested());
  }
  catch (e) {
    console.log("outer", e instanceof RangeError);
  }
  for await (const x of take(items([1, 2, 3]), 2)) {
    console.log(x);
  }
  for await (const s of take(items(["a", "b"]), 5)) {
    console.log(s);
  }
}
main();
