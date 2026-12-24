// check: no leaks
// A promise that rejects, held in an `any` and read through the type of what holds it: an object
// type's field, a `Record`, an array, a tuple, a union with the promise's value, a generic type. The
// `await` throws what it rejects with, as for a promise cast alone (#5937).
                                                                   

function f() {
  throw new RangeError("f");
}

const bag = {
  get: () => Promise.reject(new Error("g")),
  ready: Promise.reject(new Error("r")),
  list: [Promise.reject(new Error("l0")), Promise.resolve("l1"), "l2"],
  m: { k: Promise.reject(new Error("mk")), v: Promise.resolve("mv") },
  t: [Promise.reject(new Error("t0")), 7],
  f,
};

async function show(p) {
  try {
    console.log(await p);
  } catch (e) {
    console.log("caught", (e).message);
  }
}

async function main() {
  const l = bag;
  try {
    console.log(await l.get());
  } catch (e) {
    console.log("caught", (e).message);
  }
  try {
    console.log(await l.ready);
  } catch (e) {
    console.log("caught", (e).message);
  }
  for (const p of bag.list) {
    try {
      console.log(await p);
    } catch (e) {
      console.log("caught", (e).message);
    }
  }
  const m = bag.m;
  for (const k of Object.keys(m)) {
    try {
      console.log(k, await m[k]);
    } catch (e) {
      console.log("caught", (e).message);
    }
  }
  const t = bag.t;
  try {
    console.log(await t[0]);
  } catch (e) {
    console.log("caught", (e).message, t[1]);
  }
  const both = await Promise.allSettled(Object.values(bag.m));
  console.log(both.map((r) => r.status));
  (bag.m)["k"] .catch(
    (e) => console.log("then", (e).message),
  );
  await show(bag.m.v);
}

main();
