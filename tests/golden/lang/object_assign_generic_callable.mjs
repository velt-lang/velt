// The Node twin of tests/golden/lang/object_assign_generic_callable.velt; its .out is what Node
// 22 prints.
function make(name) {
  const f = (props) => `<${name}>${props.label}</${name}>`;
  f.__name = name;
  return f;
}

function compound(main, sub) {
  return Object.assign(main, sub);
}

function extend(t, s) {
  return Object.assign(t, s);
}

const Menu = compound(make("menu"), { Item: make("item"), Title: make("title") });
console.log(Menu({ label: "m" }), Menu.__name);
console.log(Menu.Item({ label: "i" }), Menu.Title.__name);
const Card = compound(make("card"), { Body: make("body") });
console.log(Card({ label: "c" }), Card.Body({ label: "b" }));

const e = extend({ id: 7 }, { tag: "x", n: 2 });
console.log(e.id, e.tag, e.n);
const twice = extend(extend({ id: 1 }, { a: true }), { b: "s" });
console.log(twice.id, twice.a, twice.b);
