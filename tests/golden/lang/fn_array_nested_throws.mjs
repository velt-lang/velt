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
  const byObject = new Map([["a", { f: () => 3 }], ["b", { f: () => {
    throw new E1("object b");
  } }]]);
  for (const k of ["a", "b"]) {
    const o = byObject.get(k);
    if (o === undefined) {
      continue;
    }
    try {
      console.log(k, o.f());
    } catch (e) {
      console.log(k, "caught", kind(e), e.message);
    }
  }
}

function deep() {
  const inner = [{ o: { f: () => 1 } }, { o: { f: () => {
    throw new E1("inner");
  } } }];
  for (const x of inner) {
    try {
      console.log("inner", x.o.f());
    } catch (e) {
      console.log("inner caught", kind(e), e.message);
    }
  }
  const m = new Map([["a", { fs: [() => {
    throw new E1("fs a");
  }] }], ["b", { fs: [() => 2] }], ["c", { fs: [() => {
    throw new E2("fs c");
  }] }]]);
  for (const k of ["a", "b", "c"]) {
    const o = m.get(k);
    if (o === undefined) {
      continue;
    }
    try {
      console.log(k, o.fs[0]());
    } catch (e) {
      console.log(k, "caught", kind(e), e.message);
    }
  }
  const three = [{ o: { fs: [() => 3] } }, { o: { fs: [() => {
    throw new E1("three 1");
  }] } }, { o: { fs: [() => {
    throw new E2("three 2");
  }] } }];
  for (const x of three) {
    try {
      console.log("three", x.o.fs[0]());
    } catch (e) {
      console.log("three caught", kind(e), e.message);
    }
  }
  const cubes = [[[() => 4]], [[() => {
    throw new E2("cube");
  }]]];
  for (const x of cubes) {
    try {
      console.log("cube", x[0][0]());
    } catch (e) {
      console.log("cube caught", kind(e), e.message);
    }
  }
  const named = [{ name: "one", run: () => 1 }, { name: "two", run: () => {
    throw new E2("two");
  } }];
  for (const o of named) {
    try {
      console.log(o.name, o.run());
    } catch (e) {
      console.log(o.name, "caught", kind(e), e.message);
    }
  }
  const pairs = [{ p: ["a", () => 5] }, { p: ["b", () => {
    throw new E1("pair b");
  }] }];
  for (const o of pairs) {
    try {
      console.log(o.p[0], o.p[1]());
    } catch (e) {
      console.log(o.p[0], "caught", kind(e), e.message);
    }
  }
  const typed = [{ f: (x) => x * 2 }, { f: (x) => {
    if (x > 1) {
      throw new E1("typed");
    }
    return x;
  } }];
  for (const o of typed) {
    try {
      console.log("typed", o.f(2));
    } catch (e) {
      console.log("typed caught", kind(e), e.message);
    }
  }
  console.log(own(1, 2));
  console.log(own("x", "y"));
}

function own(v, w) {
  const rows = [{ v: v, f: () => v }, { v: w, f: () => {
    throw new E1("own");
  } }];
  const out = [];
  for (const r of rows) {
    try {
      out.push(`${r.v}:${r.f()}`);
    } catch (e) {
      out.push(`${r.v}:caught ${kind(e)}`);
    }
  }
  return out.join(" ");
}

async function deepAsync() {
  const p = [{ o: { f: async () => 6 } }, { o: { f: async () => {
    throw new E1("p1");
  } } }, { o: { f: async () => {
    throw new E2("p2");
  } } }];
  for (const x of p) {
    try {
      console.log("p", await x.o.f());
    } catch (e) {
      console.log("p caught", kind(e), e.message);
    }
  }
  const q = new Map([["q", { f: async () => 7 }], ["r", { f: async () => {
    throw new E2("r");
  } }]]);
  for (const k of ["q", "r"]) {
    const o = q.get(k);
    if (o === undefined) {
      continue;
    }
    try {
      console.log(k, await o.f());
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
  deep();
  passed();
  await asyncs();
  await deepAsync();
}

main();
