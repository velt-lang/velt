// A program with a `Proxy` whose trap throws: its generators through `Iterable` parameters are as in
// one without (#5864).
// Node twin: proxy_throws_generators_caught.mjs.
// check: no leaks
function* nums() { yield 1; yield 2; }
function* map (it, f) { for (const x of it) yield f(x); }
function* take (n, it) { for (const x of it) if (n-- > 0) yield x; }
console.log([...take(2, map(nums(), (x) => "n" + x))]);

const p = new Proxy({ o: 1 }, {
  get(t, k) {
    if (k === "bad") throw new Error("bad");
    return t[k];
  },
});
console.log(p["o"]); try { console.log(p["bad"]); } catch (e) { console.log("c", (e).message); }
