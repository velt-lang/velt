// The Node twin of tests/golden/lang/async_never_arrow_join.velt; its .out is what Node 22 prints.
const stopI = async (s) => {
  throw new Error(s);
};
const stopF = async function (s) {
  throw new Error(s);
};
async function grow(s) {
  return s + "!";
}

async function first() {
  const xs = [stopI, grow];
  const ys = [grow, stopF];
  const g = stopI;
  const all = await Promise.all(["a", "b"].map((x) => (x == "z" ? stopI(x) : grow(x))));
  console.log(xs.length, ys.length, all);
  for (const f of [xs[0], xs[1], ys[0], ys[1]]) {
    try {
      console.log(await f("v"));
    } catch (e) {
      console.log("caught", (e).message);
    }
  }
  try {
    await g("q");
  } catch (e) {
    console.log((e).message);
  }
}

const throwsOne = async (s) => {
  if (s == "z") throw new Error(s);
  return s + "?";
};

async function second() {
  const xs = [throwsOne, grow];
  const ys = [grow, throwsOne];
  const ok = Number("1") == 1;
  const t = ok ? throwsOne : grow;
  const all = await Promise.all(["a", "b"].map((x) => (x == "z" ? throwsOne(x) : grow(x))));
  console.log(xs.length, ys.length, await t("t"), all);
}

// An `async` arrow that always throws (`Promise<never>`) in `Promise.all`, `race` and
// `allSettled`, in an array of written function type, and as a `Promise<number>`; a `switch`
// whose clauses all end, and one whose `default` calls a `never` function, end the body.
const stopA = async (s) => {
  throw new Error(s);
};
async function len(s) {
  return s.length;
}
function failN() {
  throw new Error("n");
}
async function pick(k) {
  switch (k) {
    case 1:
      return 10;
    default:
      failN();
  }
}

function side(s) {
  switch (s) {
    case "l":
      return 1;
    case "r":
      return 2;
  }
}

async function third() {
  try {
    const r = await Promise.all([stopA("all")]);
    console.log(r.length);
  } catch (e) {
    console.log("caught", e.message);
  }
  try {
    console.log("race", await Promise.race([len("ab"), stopA("race")]));
  } catch (e) {
    console.log("caught", e.message);
  }
  const s = await Promise.allSettled([stopA("settled")]);
  console.log(s.length, s[0].status);
  try {
    await Promise.all(["m"].map(async (x) => await stopA(x)));
  } catch (e) {
    console.log("caught", e.message);
  }
  const fns = [stopA];
  try {
    await fns[0]("arr");
  } catch (e) {
    console.log("caught", e.message);
  }
  const p = stopA("p");
  try {
    console.log(await p);
  } catch (e) {
    console.log("caught", e.message);
  }
  console.log(await pick(1), side("r"));
}

async function ifAwait(k) {
  if (k > 0) return 1;
  await stopA("if-fn");
}
async function swAwait(k) {
  switch (k) {
    case 1:
      return 2;
    default:
      await stopA("sw-fn");
  }
}
const ifAwaitA = async (k) => {
  if (k > 0) return 3;
  await stopA("if-arrow");
};
const swAwaitA = async (k) => {
  switch (k) {
    case 1:
      return 4;
    default:
      await stopA("sw-arrow");
  }
};
class Waits {
  async ifM(k) {
    if (k > 0) return 5;
    await stopA("if-method");
  }
  async swM(k) {
    switch (k) {
      case 1:
        return 6;
      default:
        await stopA("sw-method");
    }
  }
}
function initFail(k) {
  if (k > 0) return 7;
  const v = failN();
}
async function initFailA(k) {
  if (k > 0) return 8;
  const v = failN();
}
const condFail = (k) => {
  switch (k) {
    case 1:
      return 9;
    default:
      k > 1 ? failN() : failN();
  }
};
async function condFailA(k) {
  if (k > 0) return 10;
  k > -1 ? failN() : failN();
}

async function fourth() {
  const w = new Waits();
  const fs = [ifAwait, swAwait, ifAwaitA, swAwaitA, (k) => w.ifM(k), (k) => w.swM(k)];
  for (const f of fs) {
    console.log(await f(1));
    try {
      console.log(await f(0));
    } catch (e) {
      console.log("caught", e.message);
    }
  }
  console.log(initFail(1), condFail(1), await initFailA(1), await condFailA(1));
  for (const f of [() => initFail(0), () => condFail(0)]) {
    try {
      console.log(f());
    } catch (e) {
      console.log("caught", e.message);
    }
  }
  for (const f of [() => initFailA(0), () => condFailA(0)]) {
    try {
      console.log(await f());
    } catch (e) {
      console.log("caught", e.message);
    }
  }
}

async function main() {
  await first();
  await second();
  await third();
  await fourth();
}

main();
