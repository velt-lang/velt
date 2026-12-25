// Promises that may be missing (`undefined`, `null` or both) or stand among other values, in
// `await`, `Promise.all`, `race`, `any`, `allSettled`, `resolve`, a `return` and a `yield`
// (#5498, #5500): the value, not the promise, a rejection in the `catch` around it, and every
// microtask where Node has it. Its Node twin is the `.mjs`.
const log = [];

function show(r) {
  if (r instanceof Promise) {
    return "promise";
  }
  return r !== null && typeof r === "object" ? "object" : typeof r + " " + String(r);
}

                                     
                                             

const opt = (k) =>
  k === 0 ? undefined : k === 1 ? Promise.resolve("v") : Promise.reject(new Error("no"));
const both = (k) => (k === 3 ? null : opt(k));
const unk = (k) =>
  k === 3
    ? null
    : k === 0 ? undefined : k === 1 ? Promise.resolve({ a: 1 }) : Promise.reject(new Error("no"));
const plain = (k) => (k === 3 ? 5 : opt(k));

/** What `f` logs beside nine microtasks counted out. */
async function beside(name, f) {
  log.length = 0;
  const run = async () => {
    try {
      await f();
    } catch (e) {
      log.push("caught " + (e instanceof AggregateError ? "all" : (e).message));
    }
  };
  const count = async () => {
    for (let i = 0; i < 9; i++) {
      await null;
      log.push(String(i));
    }
  };
  await Promise.all([run(), count()]);
  console.log(name, log.join(","));
}

class Holder {
  r;
}

async function* yields(p, q) {
  yield p;
  yield q;
}

async function tried(k) {
  try {
    return show(await both(k));
  } catch (e) {
    return "caught " + (e).message;
  }
}

async function main() {
  for (let k = 0; k < 4; k++) {
    console.log("-", k);
    await beside("await", async () => {
      log.push(show(await both(k)));
    });
    await beside("await unknown", async () => {
      log.push(show(await unk(k)));
    });
    await beside("await plain", async () => {
      log.push(show(await plain(k)));
    });
    await beside("all literal", async () => {
      const [a, b] = await Promise.all([both(k), 1]);
      log.push(show(a), show(b));
    });
    await beside("all array", async () => {
      const xs = [both(k), opt(1)];
      const r = await Promise.all(xs);
      log.push(r.map((x) => show(x)).join());
    });
    await beside("all spread", async () => {
      const xs = [unk(k)];
      const r = await Promise.all([...xs, unk(1)]);
      log.push(r.map((x) => show(x)).join());
    });
    await beside("race", async () => {
      log.push(show(await Promise.race([both(k), both(1)])));
    });
    await beside("race array", async () => {
      const xs = [plain(k)];
      log.push(show(await Promise.race(xs)));
    });
    await beside("any", async () => {
      log.push(show(await Promise.any([unk(k), unk(2)])));
    });
    await beside("settled", async () => {
      const xs = [both(k), both(0)];
      const r = await Promise.allSettled(xs);
      log.push(r.map((x) => (x.status === "fulfilled" ? show(x.value) : "rejected")).join());
    });
    await beside("resolve", async () => {
      log.push(show(await Promise.resolve(both(k))));
    });
    await beside("return", async () => {
      const f = async () => both(k);
      log.push(show(await f()));
    });
    await beside("return block", async () => {
      const f = async (now) => {
        if (now) {
          return unk(k);
        }
        return undefined;
      };
      log.push(show(await f(true)), show(await f(false)));
    });
    await beside("field", async () => {
      const h = new Holder();
      if (k > 0) {
        h.r = both(k);
      }
      log.push(show(await h.r));
    });
    console.log(await tried(k));
  }
  const seen = [];
  for await (const v of yields(Promise.resolve(1), Promise.resolve("y"))) {
    seen.push(show(v));
  }
  for await (const v of yields(undefined, null)) {
    seen.push(show(v));
  }
  try {
    for await (const v of yields(undefined, Promise.reject(new Error("late")))) {
      seen.push(show(v));
    }
  } catch (e) {
    seen.push((e).message);
  }
  console.log(seen.join());
  // A `Promise<void>` that may be missing gives `undefined`.
  const nothing = (b) => (b ? Promise.resolve() : undefined);
  const both2 = await Promise.all([nothing(true), nothing(false), 3]);
  console.log(both2[0], both2[1], both2[2]);
  await Promise.resolve(nothing(true));
  await Promise.all([nothing(true), nothing(false)]);
}

main();
