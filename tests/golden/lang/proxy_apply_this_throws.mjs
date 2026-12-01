// Node twin of proxy_apply_this_throws.velt: the same program with its types removed.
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

function viaRec(r) {
  try {
    r?.t?.(1, 2);
    console.log("no call");
  } catch (e) {
    console.log("nullable record", (e).message);
  }
}

function main() {
  viaRec({ name: "r", t: traced });
  viaRec(undefined);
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
  const rec = { name: "rec", t: traced };
  try { arr?.[0]?.(1, 2); } catch (e) { console.log("typed elem", (e).message); }
  try { rec?.t?.(1, 2); } catch (e) { console.log("record", (e).message); }
  console.log("end");
}
main();
