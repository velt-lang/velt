// Node twin of proxy_text.velt.
function all(p) {
  return [String(p), `${p}`, p + "", [p].join(), `${[p]}`, String([p])].join(" | ");
}
const plain = new Proxy({ x: 9 }, {});
console.log(all(plain));
class C {
  n = 2;
  toString() {
    return "C" + this.n;
  }
  valueOf() {
    return 40 + this.n;
  }
}
console.log(all(new Proxy(new C(), {})));
console.log(all(new Proxy([1, 2], {})));
const log = [];
const traced = new Proxy(
  { x: 3 },
  {
    get(t, k, r) {
      log.push(typeof k === "symbol" ? String(k) : k);
      return Reflect.get(t, k, r);
    },
  },
);
console.log(String(traced), `${traced}`, [traced].join());
console.log(log.join(","));
const own = new Proxy(
  { x: 5 },
  {
    get(t, k, r) {
      if (k === "toString") {
        return function () {
          return "own" + this.x;
        };
      }
      if (k === "valueOf") {
        return () => 7;
      }
      return Reflect.get(t, k, r);
    },
  },
);
console.log(String(own), own + "", `${own}`);
const prim = new Proxy(
  {},
  {
    get(t, k, r) {
      if (k === Symbol.toPrimitive) {
        return (hint) => "prim-" + hint;
      }
      return Reflect.get(t, k, r);
    },
  },
);
console.log(String(prim), prim + "", `${prim}`);
const tagged = new Proxy(
  {},
  {
    get(t, k, r) {
      return k === Symbol.toStringTag ? "Tg" : Reflect.get(t, k, r);
    },
  },
);
console.log(String(tagged), tagged + "");
const arr = new Proxy([4, 5], {
  get(t, k, r) {
    return Reflect.get(t, k, r);
  },
});
console.log(String(arr), arr + "");
const bad = new Proxy(
  {},
  {
    get(t, k, r) {
      return k === Symbol.toPrimitive ? 5 : Reflect.get(t, k, r);
    },
  },
);
try {
  console.log(String(bad));
} catch (e) {
  console.log("caught", e.message);
}
const obj = new Proxy(
  {},
  {
    get(t, k, r) {
      return k === "toString" || k === "valueOf" ? () => ({}) : Reflect.get(t, k, r);
    },
  },
);
try {
  console.log(`${obj}`);
} catch (e) {
  console.log("caught", e.message);
}
const num = new Proxy(new C(), {});
console.log(num < 50, num * 2, num == 42);
const numTrap = own;
console.log(numTrap * 2, numTrap < 8);
class K {
  k = 3;
  toString() {
    return "K" + this.k;
  }
  valueOf() {
    return 100 + this.k;
  }
}
const fwd = new Proxy(new K(), {
  get(t, k, r) {
    return Reflect.get(t, k, r);
  },
});
console.log(String(fwd), fwd + "", `${[fwd]}`);
const inner = new Proxy(new K(), {});
const outer = new Proxy(inner, {});
console.log(String(outer), outer + "");
