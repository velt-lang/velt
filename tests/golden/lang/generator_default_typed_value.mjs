// Node twin of tests/golden/lang/generator_default_typed_value.velt.

function* top(n, step = 1) {
  for (let i = 0; i < n; i += step) yield i;
}

function* named(x, label = "item") {
  yield `${label}: ${x}`;
}

// A default of a dynamic type beside one of another type.
function* pair(x = "g", y = 1) {
  yield x;
  yield y;
}

async function* agen(n, step = 1) {
  for (let i = 0; i < n; i += step) yield i;
}

class Holder {
  static *each(n, by = 1) {
    for (let i = 0; i < n; i += by) yield i;
  }
  *items(n, by = 1) {
    for (let i = 0; i < n; i += by) yield i;
  }
}

const order = [];
function note(s) {
  order.push(s);
  return 1;
}
// The default is evaluated at the call, before the body runs.
function* lazy(n, step = note("default")) {
  order.push("body");
  yield n + step;
}

function viaAny() {
  return top;
}

const atTop = top;

function fromModuleConst() {
  return [...atTop(2)];
}

async function main() {
  const kt = top;
  console.log([...kt(3)]);
  console.log([...kt(5, 2)]);
  console.log([...kt(4, undefined)]);
  const kn = named;
  console.log([...kn(7)]);
  const pv = pair;
  console.log([...pv("a")]);
  console.log([...pv()]);
  console.log([...pv(undefined, 5)]);
  const ka = agen;
  const got = [];
  for await (const v of ka(3)) got.push(v);
  console.log(got);
  const ks = Holder.each;
  console.log([...ks(3)]);
  const h = new Holder();
  const m = h.items;
  console.log([...m(2)]);
  const a = viaAny();
  const it = a(3);
  it.next();
  console.log(it.next().value, it.next().value, it.next().done);
  console.log(fromModuleConst());
  const kl = lazy;
  const g = kl(1);
  order.push("made");
  console.log([...g]);
  console.log(order.join(","));
  console.log(top === kt, kt.length, kt.name);
  const fs = [top, top];
  console.log([...fs[1](2)]);
  console.log([1, 2].map((n) => [...kt(n)]));
  // Through `any`: an async generator, a static method and a method called on an instance.
  const aa = agen;
  const ai = aa(2);
  console.log((await ai.next()).value, (await ai.next()).value, (await ai.next()).done);
  const as = Holder.each;
  const si = as(2);
  console.log(si.next().value, si.next().value, si.next().done);
  const ah = h;
  const hi = ah.items(2);
  console.log(hi.next().value, hi.next().value, hi.next().done);
}
main();
