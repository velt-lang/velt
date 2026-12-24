// The Node twin of proxy_trap_throws_async.velt.
const mk = (h) => new Proxy({ a: 1, b: "x" }, h);
const g = mk({
  get(t, k, r) {
    throw new Error(`get ${String(k)}`);
  },
});
async function read(x) {
  const c = x.a;
}
async function spread(x) {
  const c = { ...x };
}
read(g).catch((e) => console.log("read", e.message));
spread(g).catch((e) => console.log("spread", e.message));
read(mk({})).then(() => console.log("no trap"));
