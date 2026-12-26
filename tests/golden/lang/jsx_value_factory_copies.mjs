// The calls `tsc` makes of jsx_value_factory_copies.velt (`"jsx": "react-jsx"`), with its runtime.
const jsx = (type, props) => ({ type, props: { ...props, made: true } });
const jsxs = (type, props) => ({ type, props: { ...props, many: true } });

const none = jsx("box", {});
console.log(JSON.stringify(none));

function empty() {
  return JSON.stringify(jsx("box", {}));
}

function given() {
  return JSON.stringify(jsx("box", { a: "1" })) + JSON.stringify(jsxs("box", { children: ["a", "b"] }));
}

console.log(empty());
console.log(given());
