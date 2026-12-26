// Node twin of json_null_optional_chain.velt: prints its .out. What JSON.parse gives is the value
// itself, with JsonValue's methods on every value that can have one: `null` can't.
const methods = {
  get(k) {
    return Object.hasOwn(this, k) ? this[k] : null;
  },
  has(k) {
    return Object.hasOwn(this, k);
  },
  set(k, v) {
    this[k] = v;
    return true;
  },
  at(i) {
    return this[i] ?? null;
  },
  isBool() {
    return typeof this.valueOf() === "boolean";
  },
  asNumber() {
    return typeof this.valueOf() === "number" ? this.valueOf() : null;
  },
};
// (A descriptor of no prototype: the methods named get and set would be read from it.)
for (const [on, name] of [
  ...Object.keys(methods).map((name) => [Object.prototype, name]),
  [Array.prototype, "at"],
]) {
  Object.defineProperty(on, name, { __proto__: null, value: methods[name], writable: true });
}

const doc = JSON.parse(
  '{"nil":null,"zero":0,"empty":"","no":false,"o":{"k":{"n":1,"nil":null}},"l":[null,7]}',
);
const names = ["nil", "zero", "empty", "no", "o", "l", "missing"];
const asked = [];

function key(k) {
  asked.push(k);
  return k;
}

function itself(v) {
  return v?.isBool() ?? "skipped";
}

const orNull = itself;
const orUndefined = itself;

function asAny(v) {
  return v?.toString() === undefined ? "skipped" : "read";
}

for (const n of names) {
  const v = doc.get(n);
  const none = v === null;
  console.log(n, none, v == null, orNull(v), orUndefined(v ?? undefined), asAny(v));
  if (v !== null) {
    console.log(" ", itself(v), v.isBool(), v?.isBool());
  }
}

function text(v) {
  return `${v == null} ${v ?? "none"} ${v?.toString() ?? "skipped"}`;
}
const textOrNull = text;
const asserted = doc.get("nil");
console.log(text(asserted), text("s"), text(doc.get("zero")));
console.log(textOrNull(asserted), textOrNull(null), textOrNull("s"), textOrNull(doc.get("no")));

console.log(doc.get("o")?.get("k")?.get("n")?.asNumber());
console.log(doc.get("o")?.get("k")?.get(key("nil"))?.get(key("not asked"))?.asNumber());
console.log(doc.get("nil")?.get(key("nor this"))?.get("n") === undefined, asked.join());
console.log(doc.get("l")?.at(0)?.asNumber() ?? "none", doc.get("l")?.at(1)?.asNumber() ?? "none");

for (const r of JSON.parse('[{"v":null,"w":null,"x":null},{"v":1,"x":{"a":2}},{"v":{},"w":0,"x":3}]')) {
  console.log(r.v?.isBool(), r.w?.isBool(), r.x?.isBool(), r.x?.get("a")?.asNumber());
}
const held = JSON.parse("{}");
held?.set("a", JSON.parse("5"));
console.log(held.get("a")?.asNumber(), held?.has("a"), held?.has("b"));
