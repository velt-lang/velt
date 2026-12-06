// Node twin of concat_generic_call_string_typed.velt.
function id(x) {
  return x;
}

function main() {
  const text = "\"q\"";
  console.log("k" + JSON.parse(text));
  let t = "k";
  t += JSON.parse(text);
  console.log(t);
  const s = JSON.parse(text) + "!";
  console.log(s);
  console.log("a" + JSON.parse(text) + "b" + JSON.parse(text));
  console.log("c " + (text.length > 1 ? JSON.parse(text) : "w"));
  console.log("i " + id(JSON.parse(text)));
  const z = id("x") + JSON.parse(text);
  console.log(z);
  let u = "u";
  u += structuredClone("z");
  console.log(u);
  const add = (x, y) => x + y;
  console.log("sum " + [1, 2].reduce(add, 0) + JSON.parse(text));
  console.log("n " + [1, 2].reduce(add, ("m" + JSON.parse(JSON.stringify("o" + id("p" + JSON.parse(text))))).length));
}
main();
