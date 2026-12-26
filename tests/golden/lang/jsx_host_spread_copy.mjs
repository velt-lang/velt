// The element's props are the object literal `tsc` writes for it; `render` is what std/jsx does with
// them.
const text = (v) =>
  String(v).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#x27;" })[c]);
function jsx(tag, props, ...children) {
  let out = `<${tag}`;
  for (const [name, value] of Object.entries(props)) {
    if (!/^[^\s"'<>/=\0-\x1f\x7f-\x9f]+$/.test(name) || /^on./i.test(name) && name !== "on") continue;
    if (["key", "ref", "children"].includes(name)) continue;
    if (value == null || value === false || typeof value === "function") continue;
    if (value === true) out += ` ${name}`;
    else if (name === "style") out += ` style="${Object.entries(value).map(([k, v]) => `${k}:${v}`).join(";")}"`;
    else out += ` ${name}="${text(value)}"`;
  }
  return `${out}>${children.flat().join("")}</${tag}>`;
}
const show = (e) => console.log(e);

class Base {
  id = "b";
  title = "a long hidden text for the heap";
}
class Sub extends Base {
  lang = "sv";
}

const copy = (p) => ({ ...p });
for (const p of [new Base(), new Sub()]) {
  const c = copy(p);
  show(jsx("p", { ...c }, "x"));
  show(jsx("p", { id: "before", class: "c", ...c }));
  const { id, ...rest } = p;
  show(jsx("b", { ...rest }, id));
}
