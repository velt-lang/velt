// A program with a `Proxy` whose trap throws: its generators through `Iterable` parameters are as in
// one without (#5864).
// Node twin: proxy_throws_generators_chain.mjs.
// check: no leaks
function* nums() { yield 1; yield 2; }
function* map (it, f) { for (const x of it) yield f(x); }
function* take (n, it) { for (const x of it) if (n-- > 0) yield x; }
function* filter (it, f) { for (const x of it) if (f(x)) yield x; }
const arr = Array.from(take(3, filter(map([1, 2, 3], (x) => x * 2), (x) => x > 2))); console.log(arr); for (const [a, b] of take(1, map(new Map([["k", 1]]), (e) => e))) console.log(a, b); class Q { it; constructor(it) { this.it = it; } *all() { yield* this.it; } } console.log([...new Q(map(nums(), (x) => x + 1)).all()].join());

const p = new Proxy({ o: 1 }, {
  get(t, k) {
    if (k === "bad") throw new Error("bad");
    return t[k];
  },
});
console.log(p["o"]);
