// A default in a destructuring declaration reads a name the same pattern bound before it, in
// array and object patterns, nested ones and a function's parameters (JavaScript evaluates the
// defaults left to right, each after the elements before it are bound).
function arrays() {
  const xs = [1];
  const [a, b = a + 1, c = a + b] = xs;
  return `${a} ${b} ${c}`;
}

function objects() {
  const o = { w: 3 };
  const { w, h = w * 2, area = w * h } = o;
  return `${w} ${h} ${area}`;
}

function nested() {
  const o = { inner: { first: 4 } };
  const { inner: { first }, second = first * 10 } = o;
  return `${first} ${second}`;
}

function params([lo, hi = lo + 5]) {
  return `${lo} ${hi}`;
}

function main() {
  console.log(arrays());
  console.log(objects());
  console.log(nested());
  console.log(params([2]));
}
main();
