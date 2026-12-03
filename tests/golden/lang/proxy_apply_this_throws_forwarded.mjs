// Node twin of proxy_apply_this_throws_forwarded.velt: the same program with its types removed.
const thrower= new Proxy((x) => x, {
  apply(t, th, args) {
    throw new Error(`boom ${th === undefined ? "u" : typeof th}`);
  },
});

class Holder {
  t= thrower;
  name = "h";
}

function main() {
  const r= { name: "r" };
  const viaGet= new Proxy(r, {
    get(t, k, recv) {
      return k === "run" ? thrower : Reflect.get(t, k, recv);
    },
  });
  try { viaGet.run(1); } catch (e) { console.log("get", (e).message); }
  const h= new Holder();
  try { h.t(1); } catch (e) { console.log("class", (e).message); }
  const nested= { inner: { t: thrower } };
  try { nested.inner.t(1); } catch (e) { console.log("nested", (e).message); }
  const plain= new Proxy((x) => x + 1, {});
  const o= { p: plain };
  console.log("no trap", o.p(1));
  console.log("end");
}
main();
