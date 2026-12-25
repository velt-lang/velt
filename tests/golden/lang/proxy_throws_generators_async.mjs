// A program with a `Proxy` whose trap throws: its generators through `Iterable` parameters are as in
// one without (#5864).
// Node twin: proxy_throws_generators_async.mjs.
// check: no leaks
function* nums() { yield 1; yield 2; }
function* map (it, f) { for (const x of it) yield f(x); }
async function* atake (n, it) { for await (const x of it) if (n-- > 0) yield x; }
async function* amap (it, f) { for (const x of it) yield f(x); }
function* take (n, it) { for (const x of it) if (n-- > 0) yield x; }
async function main() { for await (const x of atake(2, amap(nums(), (x) => "n" + x))) console.log(x); } main();

const p = new Proxy({ o: 1 }, {
  get(t, k) {
    if (k === "bad") throw new Error("bad");
    return t[k];
  },
});
console.log(p["o"]);
