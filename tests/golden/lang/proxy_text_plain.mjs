// Node twin of proxy_text_plain.velt.
const log = [];
const fwd = {
  get(t, k, r) {
    log.push(String(k));
    return Reflect.get(t, k, r);
  },
};
const lit = new Proxy({ a: 1 }, fwd);
console.log(String(lit), `${lit}`, [lit].join());
console.log(log.join(","));
console.log(lit + "");
const tagged = new Proxy({ a: 1 }, {
  get(t, k, r) {
    if (k === Symbol.toStringTag) {
      return "Tg";
    }
    return Reflect.get(t, k, r);
  },
});
console.log(String(tagged), `${tagged}`);
const arrows = new Proxy({ a: 1 }, {
  get(t, k, r) {
    if (k === "toString") {
      return () => "arrow-text";
    }
    if (k === "valueOf") {
      return () => 7;
    }
    return Reflect.get(t, k, r);
  },
});
console.log(String(arrows), arrows * 2, arrows + 1);
class K {
  n = 3;
  toString() {
    return `K${this.n}`;
  }
}
const k = new Proxy(new K(), fwd);
console.log(String(k), `${k}`);
const plain = new Proxy([1, 2], fwd);
console.log(String(plain));
