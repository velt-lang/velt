
function f(key) {
  const r = {};
  return "k=" + (key ?? r.key);
}

function g(key, o) {
  return key ?? o.name;
}

function h(n, o) {
  const v = n ?? o.count;
  console.log(v, typeof v);
}

function rest(props, key) {
  const { children, ...others } = props || {};
  return [children, key ?? others.key];
}

function getAny(o, k) {
  return o[k];
}

function viaCall(key) {
  return "c=" + (key ?? getAny({}, "key"));
}

function viaMethod(key) {
  const o = { m: () => undefined };
  return "m=" + (key ?? o.m());
}

function main() {
  console.log(f());
  console.log(f("a"));
  console.log(g(null, {}), g(null, { name: "nm" }), g("k", { name: "nm" }));
  h(undefined, {});
  h(undefined, { count: 3 });
  h(2, { count: 3 });
  console.log(rest(null), rest({ key: "x" }), rest({ key: "x" }, "y"));
  const pre = "x";
  const s = pre ?? ({}).y;
  console.log(s);
  console.log(viaCall(), viaCall("a"));
  console.log(viaMethod(), viaMethod("b"));
}

main();
