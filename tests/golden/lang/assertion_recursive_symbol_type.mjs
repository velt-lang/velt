// Node twin of assertion_recursive_symbol_type.velt.
const Text = /* @__PURE__ */ Symbol("text");
const Group = /* @__PURE__ */ Symbol("group");
const BRAND = /* @__PURE__ */ Symbol("brand");
function none() {
  return [];
}
function leaf(text) {
  return { type: Text, text, kids: none() };
}
function make(type, ...kids) {
  return { type, kids, [BRAND]: true };
}
function show(t) {
  if (t.type === Text) {
    return t.text ?? "";
  }
  const inner = t.kids.map(show).join("");
  return t.type === Group ? inner : `<${String(t.type)}>${inner}</${String(t.type)}>`;
}
console.log(show(make("p", leaf("a"), make(Group, leaf("b"), make("i", leaf("c"))))));
console.log(make("p")[BRAND], leaf("a")[BRAND]);
const last = { mark: Text, next: null };
const first = { mark: Text, next: last };
console.log(first.next === last, first.mark === Text, last.next);
const nested = { type: Group, kids: [{ type: "b", kids: none() }, leaf("x")] };
console.log(show(nested), nested.kids.length);
const doc = { root: nested, kind: Group };
console.log(doc.root === nested, show(doc.root));
const maybe = { mark: Text, next: first };
console.log(maybe?.next?.next === last);
const loose = { root: { mark: Text, next: first } };
const tight = loose;
console.log(tight.root.mark === Text, tight.root.next === first);
const maybeTight = loose;
console.log(maybeTight?.root.next === first);
const back = tight;
console.log(back.root.mark === Text);
const long = {
  mark: Text,
  next: { mark: Text, next: last }
};
const chain = long;
console.log(chain.next?.next === last, chain.mark === Text);
