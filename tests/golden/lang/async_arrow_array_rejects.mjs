function allRest(...fns) {
  return Promise.all(fns.map((f) => f()));
}

function allArr(fns) {
  return Promise.all(fns.map((f) => f()));
}

function mapAll(xs, fns) {
  const ps = [];
  for (let i = 0; i < xs.length; i++) {
    ps.push(fns[i](xs[i]));
  }
  return Promise.all(ps);
}

class Shape extends Error {}

async function named(s) {
  return s + "!";
}

async function rest() {
  console.log((await allRest(async () => 1, async () => 2)).join(","));
  try {
    await allRest(async () => 3, async () => {
      throw new Error("rest");
    });
  } catch (e) {
    console.log("caught", e.message);
  }
}

async function arr() {
  console.log((await allArr([async () => "a", async () => "b"])).join(","));
  try {
    await allArr([async () => 3, async () => {
      throw new Error("arr");
    }]);
  } catch (e) {
    console.log("caught", e.message);
  }
  try {
    await allArr([async () => {
      throw new Error("arr first");
    }, async () => 4]);
  } catch (e) {
    console.log("caught", e.message);
  }
}

async function plain() {
  const fs = [async () => 3, async () => {
    throw new Error("plain");
  }];
  for (const f of fs) {
    try {
      console.log(await f());
    } catch (e) {
      console.log("caught", e.message);
    }
  }
  const gs = [async () => {
    throw new Error("plain first");
  }, async () => 4];
  console.log(await gs[1]());
  try {
    await gs[0]();
  } catch (e) {
    console.log("caught", e.message);
  }
}

async function variable() {
  const fs = [async () => 5, async () => {
    throw new Error("variable");
  }];
  try {
    await allArr(fs);
  } catch (e) {
    console.log("caught", e.message);
  }
}

async function withParams() {
  const fs = [async (s) => s.length, async (s) => {
    if (s == "bad") throw new RangeError("range " + s);
    return 0;
  }, async (s) => {
    if (s == "") throw new Shape("shape");
    return s.length * 2;
  }];
  console.log((await mapAll(["ab", "ok", "xyz"], fs)).join(","));
  for (const xs of [["ab", "bad", "c"], ["ab", "ok", ""]]) {
    try {
      await mapAll(xs, fs);
    } catch (e) {
      const kind = e instanceof RangeError ? "range" : e instanceof Shape ? "shape" : "other";
      console.log("caught", kind, e.message);
    }
  }
}

async function mixed() {
  const fs = [named, async (s) => {
    if (s == "z") throw new Error("mixed " + s);
    return s + "?";
  }];
  for (const s of ["a", "z"]) {
    for (const f of fs) {
      try {
        console.log(await f(s));
      } catch (e) {
        console.log("caught", e.message);
      }
    }
  }
}

async function main() {
  await rest();
  await arr();
  await plain();
  await variable();
  await withParams();
  await mixed();
}

main();
