class E1 extends Error {}
class E2 extends Error {}

function kind(e) {
  return e instanceof E1 ? "e1" : e instanceof E2 ? "e2" : "error";
}

function call(label, f) {
  try {
    console.log(label, f(2));
  } catch (e) {
    console.log(label, "caught", kind(e), e.message);
  }
}

function total(rows) {
  let s = 0;
  for (const row of rows) {
    for (const f of row) {
      s += f();
    }
  }
  return s;
}

function nested() {
  const rows = [[() => 1], [() => {
    throw new E1("n");
  }]];
  for (const row of rows) {
    for (const f of row) {
      try {
        console.log(f());
      } catch (e) {
        console.log("caught", kind(e), e.message);
      }
    }
  }
  const typed = [[(x) => x + 1], [(x) => {
    throw new E2("p" + x);
  }]];
  for (const row of typed) {
    for (const f of row) {
      call("typed", f);
    }
  }
  const gaps = [[(x) => x], null, [(x) => {
    throw new E1("g1");
  }], [(x) => {
    throw new E2("g2");
  }]];
  for (const row of gaps) {
    if (row === null) {
      console.log("null row");
      continue;
    }
    for (const f of row) {
      call("gaps", f);
    }
  }
}

function objects() {
  const objs = [{ f: () => 1 }, { f: () => {
    throw new E1("o");
  } }];
  for (const o of objs) {
    try {
      console.log(o.f());
    } catch (e) {
      console.log("caught", kind(e), e.message);
    }
  }
  const named = [{ name: "ok", f: (x) => x * 10 }, { name: "bad", f: (x) => {
    throw new E2("named");
  } }];
  for (const o of named) {
    call(o.name, o.f);
  }
}

function maps() {
  const m = new Map([["a", () => 1], ["b", () => {
    throw new E1("map b");
  }]]);
  for (const k of ["a", "b"]) {
    const f = m.get(k);
    if (f === undefined) {
      continue;
    }
    try {
      console.log(k, f());
    } catch (e) {
      console.log(k, "caught", kind(e), e.message);
    }
  }
  const byNumber = new Map([[1, (x) => x], [2, (x) => {
    throw new E1("one");
  }], [3, (x) => {
    throw new E2("two");
  }]]);
  for (const [k, f] of byNumber) {
    try {
      console.log(k, f(k));
    } catch (e) {
      console.log(k, "caught", kind(e), e.message);
    }
  }
}

function passed() {
  try {
    console.log(total([[() => 1, () => 2], [() => {
      throw new E2("passed");
    }]]));
  } catch (e) {
    console.log("caught", kind(e), e.message);
  }
  console.log(total([[() => 1], [() => 2, () => 3]]));
}

async function asyncs() {
  const rows = [[async () => 6], [async () => {
    throw new E2("async row");
  }]];
  for (const row of rows) {
    for (const g of row) {
      try {
        console.log(await g());
      } catch (e) {
        console.log("caught", kind(e), e.message);
      }
    }
  }
  const objs = [{ g: async () => 5 }, { g: async () => {
    throw new E1("async field");
  } }];
  for (const o of objs) {
    try {
      console.log(await o.g());
    } catch (e) {
      console.log("caught", kind(e), e.message);
    }
  }
}

async function main() {
  nested();
  objects();
  maps();
  passed();
  await asyncs();
}

main();
