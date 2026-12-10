// The Node twin of tests/golden/lang/ctor_unset_array_tests.velt; its .out is what Node 22 prints.
function same(a) {
  return a;
}
function isSet(a) {
  return a !== undefined;
}
function pick(a, d) {
  return a ?? d;
}
class K {
  b;
  constructor(b) {
    this.b = b;
  }
}
function probe(x) {
  const l = x.f;
  const r = same(x.f);
  const k = new K(x.f);
  const m = [3];
  console.log("typeof", typeof l, typeof r, typeof k.b, typeof x.f);
  console.log("===", l === undefined, r === undefined, k.b === undefined, x.f === undefined);
  console.log("!==", l !== undefined, x.f !== undefined, l === null, k.b !== null);
  console.log("==", l == null, r == null, k.b == null, x.f == null, l != null);
  console.log("truthy", l ? "t" : "f", !l, !!r, k.b ? 1 : 2, x.f ? 1 : 2);
  if (l) {
    console.log("if l");
  } else {
    console.log("else l");
  }
  let i = 0;
  while (l && i < 1) {
    i++;
  }
  console.log("while", i);
  console.log("??", l ?? [6], r ?? [7], k.b ?? [8], x.f ?? [9], l ?? m);
  console.log("||", l || [6], r || [7], x.f || [9], l || m, m);
  console.log("&&", l && [6], k.b && [7], x.f && m, l && l, m);
  const z = l && m;
  console.log(z, typeof z);
  if (l && l.length > 0) {
    console.log("cond yes");
  } else {
    console.log("cond no");
  }
  console.log("isArray", Array.isArray(l), Array.isArray(r), Array.isArray(k.b));
  console.log("tag", typeof l === "undefined", typeof l === "object", typeof k.b === "undefined");
  console.log("param", isSet(l), isSet(x.f), pick(l, [9]), pick(x.f, m));
}
class H {
  f;
  constructor() {
    probe(this);
    this.f = [1, 2];
    probe(this);
  }
}
console.log("start");
new H();
console.log("end");
