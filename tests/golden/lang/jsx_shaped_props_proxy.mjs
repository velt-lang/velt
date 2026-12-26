// jsx_shaped_props_proxy.velt with the calls `tsc` makes of its JSX.
const seen = [];
const watched = new Proxy({ n: 1 }, {
  get(target, key) {
    seen.push(String(key));
    return target[key];
  },
  set(target, key, value) {
    seen.push(`${String(key)}=`);
    target[key] = value;
    return true;
  },
});
const counted = {};
Object.defineProperty(counted, "twice", { get: () => 2 * watched.n });

function show(v) {
  return typeof v === "function" ? "function" : typeof v === "object" ? JSON.stringify(v) : String(v);
}
function jsx(type, props, key) {
  const { children, ...rest } = props;
  const copy = { ...rest, last: 1 };
  const kids = Array.isArray(children) ? children.length : children === undefined ? "none" : typeof children;
  const has = `${"children" in props} ${"title" in props}`;
  const parts = [];
  for (const k in rest) parts.push(`${k}=${show(rest[k])}`);
  const name = typeof type === "string" ? type : "component";
  return `<${name} ${parts.join(" ")}|${Object.keys(props).join()}|${Object.keys(copy).length}|${kids}|${has}|${key ?? "-"}>`;
}
function Comp() {
  return "never called by this runtime";
}
function made(n) {
  try {
    return jsx(Comp, { a: n, b: `b${n}`, children: n + 1 });
  } catch (e) {
    return "threw";
  }
}
function log(name) {
  seen.push(name);
  return seen.length;
}

watched.n = 4;
console.log(counted.twice, seen.join());
console.log(jsx("div", { id: "one" }), jsx("div", { id: "one", title: counted.twice }));
console.log(made(1));
console.log(jsx(Comp, { a: log("a"), b: `${log("b")}` }, `${log("key")}`), seen.join());
