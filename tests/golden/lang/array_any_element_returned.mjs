// An array literal with an `any` element that leaves its function without a written result type
// (#4427): beside a `return` of a `string[]` it is one array type for both, in either order. In
// a field of a returned object it is a `string[]`, so that the object goes where one is
// expected: an object type, an interface, through `async` and a nested object.
const a = "z";
const flag = a === "z";






function needs(xs) {
  return xs.length;
}

function first(b) {
  if (b) {
    return ["y", a];
  }
  return ["x"];
}

function second(b) {
  if (b) {
    return ["x"];
  }
  return ["y", a];
}

function make() {
  return { args: ["x", a], n: 1 };
}

async function makeLater() {
  return { args: ["x", a], n: 2 };
}

const makeArrow = (n) => ({ args: ["x", a], n });

function makeLocal() {
  const o = { args: ["x", a], n: 4 };
  o.args.push("more");
  return o;
}

function makeEither(b) {
  return b ? { args: ["x", a], n: 5 } : { args: ["y"], n: 6 };
}

function makeNested() {
  return { command: { args: ["x", a], n: 7 }, name: "nested" };
}

function run(c) {
  return `${c.args.join()} ${c.n}`;
}

async function main() {
  console.log(needs(first(false)), needs(first(true)), needs(second(true)), needs(second(false)));
  console.log(first(true).join(), first(false).concat(["q"]).join(), second(false)[1]);
  const typed = make();
  const command = make();
  const later = await makeLater();
  console.log(typed.args.join(), run(command), run(later), run(makeArrow(3)), run(makeLocal()));
  console.log(run(makeEither(flag)), run(makeEither(!flag)), run(makeNested().command));
  const made = make();
  const same = made;
  made.args.push("w");
  console.log(same.args.join(), made.args.length);
}

main();
