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

const at = { lang: "en, a long text for the heap", id: "a", dir: "ltr" };
show(jsx("p", { ...at }, "x"));
show(jsx("p", { id: "before", class: "c", ...at }));
show(jsx("p", { ...at, id: "after", lang: "sv" }));
show(jsx("my-tag", { ...at, n: 1 }));

function Wrap(p) {
  const { id, ...rest } = p;
  return jsx("b", { class: id, ...rest }, id);
}
show(Wrap({ ...at }));
show(Wrap({ id: "only", title: "t" }));

const maybe = (o) => jsx("i", { class: "m", ...o });
show(maybe(at));
show(maybe(undefined));

const list = [{ id: "a", hidden: true }, { id: "b" }, { id: "c", tabindex: 3, x: 1.5 }];
show(jsx("ul", {}, list.map((a) => jsx("li", { ...a }, a.id))));

const record = { title: "of a record, a long text for the heap", id: "r" };
show(jsx("p", { id: "x", ...record, class: "c" }, "y"));
show(jsx("p", { id: "x", ...record, ...at }));
const none = {};
show(jsx("p", { id: "x", ...none, title: "t" }, "y"));

const parsed = JSON.parse('{"id":"j","n":4,"on":true,"off":false,"title":null,"style":{"color":"red"}}');
const props = { ...parsed, go: () => 1, o: { a: 1 }, l: [1, 2] };
show(jsx("p", { title: "g", ...props }));
show(jsx("p", { id: "x", title: "t", ...{ id: null, title: undefined } }));

const hostile = {
  'a"b': "1",
  "x><script>": "2",
  "a b": "3",
  "a=b": "4",
  "": "5",
  onclick: "steal()",
  "data-ok": '"><script>',
};
show(jsx("p", { ...hostile }));
show(jsx("p", { ...{ key: "k", ref: "r", children: "c", id: "kept" } }, "own"));
