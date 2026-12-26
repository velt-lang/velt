// Node twin of any_builtin_callback_throws.velt.
const u = [3, 1, 2];
class Boom extends Error {
  constructor(n) {
    super("boom " + n);
    this.n = n;
    this.name = "Boom";
  }
  n;
}
const at = (n) => {
  if (n === 1) {
    throw new Boom(n);
  }
  return n;
};
const run = (name, f) => {
  try {
    console.log(name, f());
  } catch (e) {
    console.log(name, "caught", String(e), e instanceof Boom ? e.n : typeof e);
  }
};
run("map", () => u.map((v) => at(v)));
run(
  "forEach",
  () => u.forEach((v) => {
    at(v);
  })
);
run("filter", () => u.filter((v) => at(v) > 0));
run("some", () => u.some((v) => at(v) > 9));
run("every", () => u.every((v) => at(v) > 0));
run("find", () => u.find((v) => at(v) > 9));
run("findIndex", () => u.findIndex((v) => at(v) > 9));
run("reduce", () => u.reduce((a, v) => a + at(v), 0));
run("reduceRight", () => u.reduceRight((a, v) => a + at(v), 0));
run("flatMap", () => u.flatMap((v) => [at(v), "x"]));
run("sort", () => u.slice().sort((a, b) => at(a) - b));
run("sort ok", () => u.slice().sort((a, b) => a - b));
run("held", () => u.map(at));
const strs = ["a", "b"];
const objs = [{ v: 1 }, { v: 2 }];
const mixed = [1, "s", null, [1]];
run(
  "strings",
  () => strs.map((s2) => {
    if (s2 === "b") {
      throw "text";
    }
    return s2 + s2;
  })
);
run("objects", () => objs.filter((o) => at(o.v)));
const m = /* @__PURE__ */ new Map([
  ["k", 2],
  ["l", 1]
]);
const s = /* @__PURE__ */ new Set([2, 1]);
run(
  "Map",
  () => m.forEach((v, k, w2) => {
    console.log(k, w2.size);
    at(v);
  })
);
run(
  "Set",
  () => s.forEach((v) => {
    console.log(v);
    at(v);
  })
);
class Tags extends Set {
  extra = "e";
}
const tags = new Tags([2, 1]);
run(
  "Tags",
  () => tags.forEach((v, _k, w2) => {
    console.log(w2.extra);
    at(v);
  })
);
const t = "a1b1";
run("replace", () => t.replace(/\d/, (d) => at(+d)));
run("replaceAll", () => t.replaceAll("1", (d) => at(+d)));
run("replace ok", () => t.replace(/\d/g, (d) => "<" + d + ">"));
run(
  "nested",
  () => u.map((v) => {
    try {
      return at(v);
    } catch {
      return u.map((w2) => at(w2 + 1)).length;
    }
  })
);
let fin = 0;
run("finally", () => {
  try {
    return u.map(at);
  } finally {
    fin++;
  }
});
console.log(fin);
const deep = (n) => n === 0 ? u.map(at) : u.slice(0, 1).flatMap(() => deep(n - 1));
run("deep", () => deep(3));
const later = async (v) => {
  await null;
  return u.map((x) => at(x + v));
};
console.log(await later(5));
try {
  await later(0);
} catch (e) {
  console.log("async", String(e));
}
await Promise.all([later(0), later(1)]).catch((e) => console.log("all", String(e)));
function* gen() {
  yield 1;
  yield u.some((v) => at(v) > 9);
}
try {
  for (const g of gen()) {
    console.log(g);
  }
} catch (e) {
  console.log("gen", String(e));
}
class C {
  list = [1];
  go() {
    return this.list.map((v) => this.bad(v));
  }
  bad(v) {
    return at(v);
  }
}
run("this", () => new C().go());
run("call", () => u["map"]((v) => at(v)));
const sorts = (n, f) => {
  try {
    console.log(n, f());
  } catch (e) {
    console.log(n, "caught", String(e));
  }
};
const w = [3, 1, 2];
sorts(
  "num",
  () => w.sort(() => {
    throw new Error("c");
  })
);
console.log(w);
sorts("ok", () => w.sort((a, b) => b - a));
console.log(w);
const ws = ["b", "a", void 0, "c"];
sorts(
  "str",
  () => ws.sort((a, b) => {
    if (a === "c" || b === "c") {
      throw "C";
    }
    return a < b ? -1 : 1;
  })
);
sorts("s2", () => ws.sort((a, b) => a < b ? 1 : -1));
const wo = [{ k: 2 }, { k: 1 }];
sorts("obj", () => wo.sort((a, b) => a.k - b.k));
const wb = [true, false];
sorts("bool", () => wb.sort((x, y) => Number(x) - Number(y)));
sorts("def", () => w.sort());
const big = Array.from({ length: 100 }, (_, i) => i * 37 % 101);
sorts("big", () => big.sort((a, b) => a - b).join());
sorts("nan", () => big.sort(() => NaN).length);
const st = [
  [1, "a"],
  [1, "b"],
  [0, "c"]
];
sorts("stable", () => st.sort((a, b) => a[0] - b[0]));
