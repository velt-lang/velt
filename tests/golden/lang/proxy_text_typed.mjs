// Node twin of proxy_text_typed.velt.
const p = new Proxy({ x: 9 }, {});
console.log(String(p));
console.log(`${p}`, p + "", [p].join(), `${[p]}`, String([p]));
class C {
  toString() {
    return "C!";
  }
}
const q = new Proxy(new C(), {});
console.log(String(q), `${q}`, q + "", [q].join(), `${[q]}`, String([q]));
const r = new Proxy({ x: 9 }, { get: (t, k, rc) => Reflect.get(t, k, rc) });
console.log(String(r), `${r}`, r + "", [r].join());
