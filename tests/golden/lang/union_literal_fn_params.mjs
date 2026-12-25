// The Node twin of tests/golden/lang/union_literal_fn_params.velt (the same program without its types).
const first = {
  onError: (e, info) => {
    console.log(e.message, info.toUpperCase());
  },
};
if ("onError" in first)
  first.onError?.(new Error("variable"), "a");
function use(o = { onError: (e) => console.log("default", e.message) }) {
  if ("onError" in o)
    o.onError?.(new Error("argument"), "b");
  else
    console.log("no handler");
}
use({ onError: (e, info) => console.log(e.message.length, info) });
use({
  onError(e) {
    console.log("method", e.message);
  },
});
use({ id: 1 });
use();
class App {
  name;
  constructor(name) {
    this.name = name;
  }
}
async function render(app, options) {
  const name = typeof app === "string" ? app : app.name;
  try {
    if (name === "bad")
      throw new Error("render " + name);
    return `<p>${name}</p>`;
  }
  catch (e) {
    return options?.onError?.(e, "setup") ?? "none";
  }
}
console.log(await render("ok", { onError: (e, info) => e.message + info }));
console.log(await render(new App("bad"), { onError: (e, info) => `${info}: ${e.message}` }));
console.log(await render("bad"));
const num = { f: (n) => n + 1 };
const text = { f: (n) => n.toFixed(1) };
console.log(num.f(1), text.f(2));
const two = { g: (n, s) => n.toFixed(1) + s.length };
if ("g" in two)
  console.log("two parameters");
const tagged = { kind: "s", f: (s) => s.toUpperCase() };
if ("kind" in tagged && tagged.kind === "s")
  console.log(tagged.f("tagged"));
const list = { list: [(n) => n + 1, (n) => n * 2] };
if ("list" in list)
  console.log(list.list?.map((f) => f(5)));
const pair = { pair: [1, (n) => n.toFixed(2)] };
if ("pair" in pair)
  console.log(pair.pair?.[1](3));
const deep = { on: { err: (e) => e.message } };
console.log(deep.on?.err?.(new Error("nested")));
const yes = num.f(1) > 0;
const branch = { on: yes ? { err: (e) => e.message + "!" } : undefined };
console.log(branch.on?.err?.(new Error("branch")));
const base = { k: 4 };
const spread = { ...base, onError: (e) => console.log("spread", e.message) };
if ("onError" in spread)
  spread.onError?.(new Error("beside"), "c");
// A type parameter found from another argument.
function apply(v, o) {
  return "map" in o && o.map ? o.map(v) : v;
}
console.log(apply(3, { map: (v) => v * 2 }), apply("q", { map: (v) => v + "!" }), apply(1, { id: 2 }));
const mixed = [{ f: (n) => n.toFixed(1) }, { f: "text" }, { f: 7 }, { id: 9 }];
for (const m of mixed) {
  if ("id" in m)
    console.log("id", m.id);
  else
    console.log(typeof m.f === "function" ? m.f(3) : m.f);
}
const nothing = { w: null };
console.log(nothing.w);
const five = { k: 5, v: 5 };
console.log(five.k, five.v);
export {};
