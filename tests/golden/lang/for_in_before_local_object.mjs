// A `for...in` loop lists keys with the built-in `Object.keys`, so it reads no variable: a
// file's own `Object` declared after the loop, at the top level or in a block, is no read
// before its declaration (in JavaScript `for...in` doesn't read `Object` either).
const scores = { a: 1, b: 2 };
for (const k in scores) {
  console.log("top", k);
}
{
  for (const k in { x: 1 }) {
    console.log("block", k);
  }
  const Object = { name: "block" };
  console.log(Object.name);
}
const show = () => {
  for (const k in scores) {
    console.log("arrow", k);
  }
};
show();
const Object = { name: "mine" };
console.log(Object.name);
