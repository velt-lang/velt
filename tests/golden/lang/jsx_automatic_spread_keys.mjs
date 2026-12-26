// The elements of the program as the calls JSX compiles to.
const jsx = (type, props, key) => ({ type, props, key: key ?? null });

function render(v) {
  if (v === null || v === undefined || v === false || v === true) return "";
  if (typeof v === "string" || typeof v === "number") return String(v);
  if (Array.isArray(v)) return v.map((x) => render(x)).join(",");
  const kids = render(v.props.children);
  const keys = Object.keys(v.props).filter((k) => k !== "children");
  const attrs = keys.map((k) => `${k}=${JSON.stringify(v.props[k])}`).join(" ");
  const key = v.key === null ? "" : ` #${v.key}`;
  if (typeof v.type === "string") return `<${v.type}${attrs ? " " + attrs : ""}${key}>${kids}</${v.type}>`;
  return `F{${attrs}${key}}(${render(v.type(v.props))})`;
}

let reads = 0;
function hidden(more) {
  reads += 1;
  return Object.assign({}, more, { label: `label ${reads}, a long text` });
}

function Keys(props) {
  return jsx("text", { children: JSON.stringify(props) });
}

function Wrap(props) {
  const { label, ...rest } = props;
  return jsx(Keys, { label: `wrapped ${label}`, ...rest });
}

const at = hidden({ title: "t", list: [1, 2] });
console.log(render(jsx("box", { ...at })));
console.log(render(jsx(Keys, { ...at })));
console.log(render(jsx(Keys, { tone: "before", ...hidden({ tone: "spread", more: 1 }) })));
console.log(render(jsx(Keys, { ...hidden({ tone: "spread" }), tone: "after" })));
console.log(render(jsx(Keys, { ...hidden({ a: 1 }), ...hidden({ b: 2, a: 3 }) })));
console.log(render(jsx(Keys, { ...hidden({ title: "once" }), children: "child" })));
console.log(render(jsx(Wrap, { ...at })));
console.log(render(jsx(Keys, { ...hidden({}) }, "k")));
console.log(render(jsx(Keys, { ...{ count: 1, label: "of a view", more: 2 } })));
const sources = [{ title: "there" }, undefined];
for (const source of sources) {
  console.log(render(jsx(Keys, { label: "before", ...source })));
}
const plain = { label: "plain" };
console.log(render(jsx(Keys, { ...plain })), render(jsx("box", { ...plain, border: "single" })));
console.log(reads);
