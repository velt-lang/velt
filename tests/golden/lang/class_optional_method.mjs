// A class's optional method without a body (`m?(x: T): R`, also generic) and a `declare`d
// optional field: TypeScript emits no property for either, so Node's object has none until
// the program assigns one (`in`, `Object.keys`, `for...in`, printing, spreads).
class Hooks {
  name = "h";
}
class Counted {
  label = "c";
}
const h = new Hooks();
console.log(h.onEvent === undefined, h.map === undefined, "onEvent" in h, "map" in h);
console.log(Object.keys(h));
const seen = [];
for (const k in h) seen.push(k);
console.log(seen, Object.keys({ ...h }));
h.onEvent = (kind) => `got ${kind}`;
console.log("onEvent" in h, Object.keys(h), h.onEvent?.("click"));
if (h.onEvent) console.log(h.onEvent("key"));
const c = new Counted();
const into = {};
Object.assign(into, c);
console.log(into);
console.log(c, Object.keys(c), JSON.stringify(c), "count" in c, { ...c });
const a = c;
const { count = 9 } = c;
console.log("count" in a, Reflect.has(a, "count"), Reflect.ownKeys(a), Object.entries(a), { ...a }, count);
const replaced = [];
JSON.stringify(c, (k, v) => {
  replaced.push(k);
  return v;
});
console.log(replaced);
c.count = 3;
console.log(c, Object.keys(c), JSON.stringify(c), "count" in c, { ...c });
console.log("count" in a, Reflect.has(a, "count"), Reflect.ownKeys(a), Object.entries(a), { ...a });
