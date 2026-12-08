// The Node twin of tests/golden/std/json_key_list_unread.velt.

let calls = 0;
class Data {
  v = 3;
  toJSON() {
    calls++;
    return { data: this.v };
  }
}
console.log(JSON.stringify({ keep: 1, data: new Data() }, ["keep"]), calls);
console.log(JSON.stringify({ keep: 1, data: new Data() }, ["keep"]), calls);
let gets = 0;
const lit = {
  keep: 1,
  get g() {
    gets++;
    return 2;
  },
};
console.log(JSON.stringify(lit, ["keep"]), gets, JSON.stringify(lit, ["g"]), gets);
console.log(JSON.stringify({ lit, keep: 0 }, ["keep"]), gets, JSON.stringify({ lit }, ["lit", "g"]), gets);
const log = [];
class T {
  constructor(n) {
    this.n = n;
  }
  toJSON(key) {
    log.push(`${this.n}@${key}`);
    return this.n;
  }
}
class Inner {
  keep = new T("ik");
  drop = new T("id");
}
const o = { keep: new T("k"), drop: new T("d"), inner: { keep: new T("nk"), drop: new T("nd") } };
console.log(JSON.stringify(o, ["keep", "inner"]), log.join(","));
log.length = 0;
console.log(JSON.stringify(o, ["keep", "inner"], 2), log.join(","));
log.length = 0;
console.log(JSON.stringify([new Inner(), new T("e")], ["keep"]), log.join(","));
log.length = 0;
const r = { a: new T("ra"), b: new T("rb") };
console.log(JSON.stringify(r, ["b"]), log.join(","));
log.length = 0;
console.log(JSON.stringify({ x: new T("x"), y: new T("y") }, []), log.join(","));
log.length = 0;
console.log(JSON.stringify(o, ["drop"]), log.join(","));
log.length = 0;
const keys = ["keep"];
console.log(JSON.stringify(o, keys, "-"), log.join(","));
log.length = 0;
// A toJSON that calls JSON.stringify itself: no list applies there.
class Nest {
  inner = { keep: 1, other: new T("no") };
  toJSON() {
    return JSON.stringify(this.inner);
  }
}
console.log(JSON.stringify({ keep: new Nest(), other: 3 }, ["keep"]), log.join(","));
log.length = 0;
// Arguments first, then the toJSON calls.
const order = [];
class Ord {
  toJSON() {
    order.push("toJSON");
    return 1;
  }
}
function value() {
  order.push("value");
  return { a: new Ord() };
}
function list() {
  order.push("keys");
  return ["a"];
}
console.log(JSON.stringify(value(), list()), order.join(","));
// An optional member and one that may be undefined.
class Opt {
  a = new T("oa");
  b = new T("ob");
}
console.log(JSON.stringify(new Opt(), ["b"]), log.join(","));
log.length = 0;
// What a `toJSON` returns is written with the list too.
class Res {
  toJSON() {
    return { keep: new T("rk"), drop: new T("rd") };
  }
}
console.log(JSON.stringify({ r: new Res(), drop: new Res() }, ["r", "keep"]), log.join(","));
// A `toJSON` that writes with `writeJson`: no list applies there either.
class Writes {
  toJSON() {
    return JSON.stringify({ p: new T("p"), q: new T("q") });
  }
}
console.log(JSON.stringify({ w: new Writes(), z: 1 }, ["w"]), log.join(","));
log.length = 0;
console.log(JSON.stringify({ w: new Writes(), z: 1 }, ["w"]), log.join(","));
log.length = 0;
// A getter that writes with `writeJson`: no list applies there.
const writer = {
  keep: 1,
  get g() {
    return JSON.stringify({ p: new T("gp"), q: new T("gq") });
  },
};
console.log(JSON.stringify(writer, ["g"]), log.join(","));
log.length = 0;
