// Node twin of any_union_record.velt.
const a = new Proxy({ a: 1, b: 2 }, {});

function f(x) {
  return typeof x === "object" ? x.a : x;
}

console.log(f(a), f("s"));
const o = { a: 7 };

class Foo {
  a = 8;
}

const foo = new Foo();
console.log(f(o), f(foo));

function style(x) {
  const s = x;
  if (s === null) {
    return "n";
  }
  if (typeof s === "string") {
    return s;
  }
  if (Array.isArray(s)) {
    return "arr";
  }
  return Object.keys(s).join();
}

console.log(style(o), style("q"), style(null), style([1]), style(a));
