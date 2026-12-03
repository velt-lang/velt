// Node twin of proxy_apply_this_throws_this_fn.velt: the same program with its types removed.
const named = function (x) { return `${this.name}+${x}`; };
const add = (a, b) => a + b;
const traced = new Proxy(add, {
  apply(t, th, args) {
    throw new Error(`boom ${th === undefined ? "u" : th.name}`);
  },
});

function inner(o) {
  try {
    o["t"](1, 2);
  } catch (e) {
    console.log("caught", (e).message);
  }
}

function main() {
  const o = { name: "o", t: traced };
  const k = "t";
  const arr = [traced];
  try { traced(1, 2); } catch (e) { console.log("plain", (e).message); }
  try { o[k](1, 2); } catch (e) { console.log("index", (e).message); }
  try { arr[0](1, 2); } catch (e) { console.log("elem", (e).message); }
  inner(o);
  try { (o["t"])(1, 2); } catch (e) { console.log("paren", (e).message); }
  try { o.t(1, 2); } catch (e) { console.log("member", (e).message); }
  try { o?.[k]?.(1, 2); } catch (e) { console.log("optional", (e).message); }
  const q = { name: "q", f: named };
  console.log(q.f(1), q["f"](2));
  console.log("end");
}
main();
