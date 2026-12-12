// Node twin of record_proxy_symbols.velt.
const S = Symbol("s");
const raw = { a: 1, [S]: 2 };
const p =
  new Proxy(raw, {
    get(t, k) {
      return k === S ? "sym" : t[k];
    },
  });
console.log(p[S], p.a, (p)[S]);
p[S] = 5;
console.log(raw[S]);
