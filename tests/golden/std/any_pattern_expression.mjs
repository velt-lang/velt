// check: no leaks
// A string method whose pattern is a call, an element, `a ?? b`, `x!`, an `await` or `c ? a : b`
// that gives an `any`, a `string | RegExp` or a `RegExp` (#5600). Before, the first two stopped the
// program or were refused.
const s = "abab";
const a = [/b/, "b"];
const p = () => /b/;
const n = null;
const o = {
  get() {
    return /b/;
  },
};
const rs = [/a/g, "a"];

class H {
  of() {
    return /b/g;
  }
  pat() {
    return /a/;
  }
}

const h = new H();
console.log(s.replace(a[0], "x"), s.replace(a[1], "y"));
console.log(s.replace(p(), "x"), s.split(p()));
console.log(s.replace(o.get(), "x"), s.split(o.get()));
console.log(s.search(a[0]), s.match(a[0]));
console.log(s.replace(s.length < 9 ? /b/ : "a", "T"), s.replace(s.length > 9 ? /b/ : "a", "T"));
console.log(s.replace(s.length < 9 ? "a" : /b/, "T"), s.replace(s.length < 9 ? /b/ : /a/, "T"));
const m = new Map                         ([
  ["a", /b/g],
  ["b", "ab"],
]);
console.log(
  s.replace(m.get("a"), "_"),
  s.replaceAll(m.get("b"), "-"),
  s.replace(m.get("zz") ?? /a/, "!"),
);
console.log(s.replace(n ?? /b/, "x"), s.replace(n || "b", "x"));
console.log(
  s.replace(h.of(), "x"),
  s.replace(h.pat(), "x"),
  s.replace(new H().of(), (m) => m.toUpperCase()),
);
console.log(
  s.replace(rs[0], "1"),
  s.replace(rs[1], "2"),
  s.replaceAll(rs[0], (m, at) => `${m}${at}`),
);
for (const r of rs) {
  console.log(s.split(r));
}
const f = async () => /b/g;
console.log(s.replace(await f(), "w"));
console.log(s.replace(["a", "b"][1], "q"), s.split(["a"][0]), s.replace(String(s[0]), "k"));
const mk = () => /(b)/g;
const res = [/a/];
console.log(s.replace(mk(), "x"), s.split(res[0]), s.replace(res[0], "z"));
console.log(
  s.replace(/b/g, "x"),
  s.search(mk()),
  s.match(mk()),
  [...s.matchAll(mk())].length,
);
console.log(s.replace(s.length < 9 ? /b/ : /a/, (m) => m + m), s.replaceAll(mk(), "$1$1"));

function clean(name, dflt) {
  return (name || dflt).replace(/-/g, "_");
}
console.log(clean("", "a-b-c"), clean("x-y", 1), clean("", "p-q").split(/_/));
