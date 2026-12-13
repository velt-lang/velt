// The Node twin of tests/golden/lang/nullish_object_default.velt; its .out is what Node 22 prints.
// `x ?? y` where the default is an `object` (not an `any`) gives the left side's payload or the
// default, never the left side's `undefined` (#379): a `WeakMap<object, object>` lookup over the
// key, a lazily made copy over the original, and an optional field's default that is a
// conditional or a call, assigned and read in one expression.
const raws = new WeakMap ();
const seen = new Set ();

function rawOf(value) {
  if (value === null || typeof value !== "object") return value;
  const raw = (raws.get(value) ?? value);
  if (seen.has(raw)) return "seen";
  seen.add(raw);
  return raw === value ? "self" : "mapped";
}

function strip(v, keys) {
  if (v === null || typeof v !== "object") return v;
  let copy;
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    if (key === "x") {
      if (!copy) {
        copy = {};
        for (let j = 0; j < i; j++) {
          const kj = keys[j];
          copy[kj] = (v)[kj];
        }
      }
      copy[key] = 1;
    }
  }
  return copy ?? v;
}

function pick(a, b) {
  return a ?? b;
}

function isSvg() {
  return true;
}
function maybe() {
  return undefined;
}
function resolve(o, n, host) {
  const ns = (n.ns = o.ns ?? (host ? host("svg") : false));
  const flag = ns;
  const ns2 = (n.ns = o.ns ?? isSvg());
  const flag2 = ns2;
  const m = (n.n = o.n ?? maybe());
  return `${flag} ${flag2} ${m} ${n.ns}`;
}

const a = { a: 1 };
const b = { b: 2 };
raws.set(b, a);
console.log(rawOf(a), rawOf(b), rawOf(a), rawOf(3));
console.log(JSON.stringify(strip({ a: 2, x: 3 }, ["a", "x"])), JSON.stringify(strip({ a: 2 }, ["a"])));
console.log(pick(undefined, b) === b, pick(a, b) === a);
console.log(resolve({}, {}));
console.log(resolve({ ns: false, n: 2 }, {}, (t) => t === "svg"));
console.log(resolve({}, {}, (t) => t === "svg"));
