// The elements of the program as the calls JSX compiles to.
function show(v) {
  return typeof v === "function" ? "function" : typeof v === "object" ? JSON.stringify(v) : String(v);
}

function jsx(type, props, key) {
  const { children, ...rest } = props;
  const copy = { ...rest, last: 1 };
  const kids = Array.isArray(children) ? children.length : children === undefined ? "none" : typeof children;
  const has = `${"children" in props} ${"title" in props}`;
  const seen = [];
  for (const k in rest) seen.push(`${k}=${show(rest[k])}`);
  const name = typeof type === "string" ? type : "component";
  return `<${name} ${seen.join(" ")}|${Object.keys(props).join()}|${Object.keys(copy).length}|${kids}|${has}|${key ?? "-"}>`;
}

const order = [];
function log(name, v) {
  order.push(name);
  return v;
}

function hidden(more) {
  return Object.assign({ title: "a title of its own" }, more);
}

function Comp() {}

const at = hidden({ extra: 1, list: [1, 2] });
console.log(jsx("div", { a: 1, ...at }));
console.log(jsx("div", { ...at, z: 2 }));
console.log(jsx("div", { a: 1, ...at, z: 2 }));
console.log(jsx("div", { extra: "before", ...at }));
console.log(jsx("div", { ...at, extra: "after", title: "after" }));
console.log(
  jsx(Comp, { a: log("a", 1), ...log("at", hidden({ a: 7, b: 8 })), z: log("z", 3), children: "text" }, "k"),
);
console.log(order.join());
console.log(jsx("div", { ...at, between: 0, ...hidden({ extra: 3, more: 4 }) }));
const plain = { title: "plain" };
console.log(jsx("div", { a: 1, ...plain, z: 2 }), jsx("div", { ...hidden({}), z: 2 }));
for (let i = 0; i < 3; i++) {
  console.log(jsx("div", { n: i, ...hidden(i % 2 === 0 ? { even: i } : { odd: i, z: "hidden" }), z: i }));
}
