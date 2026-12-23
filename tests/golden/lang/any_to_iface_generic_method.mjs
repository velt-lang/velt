// An object held as `any` cast to an interface with generic methods, or with members of other types
// than the object's (sigx's async state: getters, `match<R>(arms: Arms<T, R>)`, methods taking
// `any`): each member converts its arguments and its result through `any`, as Node calls the one
// object. What an arm throws is caught.
const seen = [];
function provide(value, has) {
  return {
    get state() {
      return has ? "ready" : "pending";
    },
    get value() {
      return has ? value : undefined;
    },
    match(arms) {
      return has ? arms.ready(value) : arms.pending?.();
    },
    refresh: () => Promise.resolve(),
    at(i, sep) {
      return i + sep + i;
    },
    put(v) {
      seen.push(v);
    },
  };
}
function use (v, has) {
  return provide(v, has);
}
const obj = { id: 7, tags: ["a"] };
const s = use(obj, true);
console.log(
  s.state,
  s.value === obj,
  s.match({ ready: (o) => o.tags.length + o.id }),
  s.match({ ready: (o) => o }) === obj,
);
console.log(
  s.match({ ready: (o) => (o.id > 5 ? "big" : null) }),
  s.match({ ready: () => undefined }),
);
const w = use(3, false);
console.log(
  w.state,
  w.value,
  w.match({ ready: (n) => n + 1 }),
  w.match({ pending: () => "wait", ready: (n) => "n" + n }),
);
console.log(use("t", true).match({ ready: (t) => [t, t] })?.join("-"), s.at(4, ":"));
s.put(obj);
s.put({ id: 1, tags: [] });
console.log(seen.length, seen[0] === obj);
try {
  s.match({
    ready: () => {
      throw new Error("arm");
    },
  });
} catch (e) {
  console.log((e).message);
}
const two = { first: (a, b) => a, list: (a) => [a, a] };
console.log(two.first(1, "x") + 1, two.first("s", 2).toUpperCase(), two.list(4).length);
async function main() {
  await s.refresh();
  console.log("done");
}
main();
