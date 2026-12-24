"use strict";
// A generic async generator may meet a promise in the value it yields, whose rejection is as unknown
// as what a function called through `any` throws. Given to a parameter whose type names no error
// (`AsyncIterable<T>`), it is taken all the same, and every `catch` of the program goes on taking its
// errors, as in Node: around a call through `any`, in a generic function that awaits a promise held in
// an `any`, and around a loop over the same generator with a promise that rejects.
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
async function* mapped(from, f) {
  for await (const x of from) {
    yield f(x);
  }
}
async function collect(from) {
  const out = [];
  for await (const x of from) {
    out.push(x);
  }
  return out;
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
async function settle(x) {
  try {
    await x;
    return "fine";
  }
  catch (e) {
    return "lost " + String(e);
  }
}
function* checks(ks) {
  for (const k of ks) {
    yield api.check(k);
  }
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
  // Printed as the generator it is.
  const held = items([1]);
  console.log(held, { held });
  // Several in a row: nothing can come out of them, so the compiler warns of nothing.
  console.log(await collect(mapped(take(items([1, 2]), 9), (x) => "n" + x)));
  console.log(await settle(api.load(1)), await settle(api.load(2)));
  try {
    for await (const x of items([2, Promise.reject(new RangeError("held"))])) {
      console.log(x);
    }
  }
  catch (e) {
    console.log("caught", String(e));
  }
  try {
    for (const s of checks([1, 2])) {
      console.log(s);
    }
  }
  catch (e) {
    console.log("caught", String(e));
  }
}
main();
