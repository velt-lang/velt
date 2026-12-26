// The calls `tsc` makes of jsx_value_factory_throws.velt (`"jsx": "react-jsx"`), with its runtime.
const make = (type, props) => {
  if (type === "bad") throw new Error("no element " + type);
  return { type, props: { ...props, made: true } };
};
const jsx = make;
const jsxs = Object.assign((type, props) => make(type, { ...props, many: true }), { runtime: "value" });

const none = jsx("box", {});
console.log(none.type, JSON.stringify(none.props));
console.log(JSON.stringify(jsx("box", { a: "1" })));
console.log(JSON.stringify(jsxs("box", { children: ["a", "b"] })));

function bad(many) {
  return many ? jsxs("bad", { children: ["a", "b"] }) : jsx("bad", {});
}

for (const many of [false, true]) {
  try {
    console.log(bad(many).type);
  } catch (e) {
    console.log("caught", e.message);
  }
}

try {
  console.log(jsx("bad", {}).type);
} catch (e) {
  console.log("caught here", e.message);
}
