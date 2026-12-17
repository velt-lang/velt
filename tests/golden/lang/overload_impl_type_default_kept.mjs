function f(x) {
  return typeof x === "string" ? "a:" + x : x;
}
console.log(f("x"));
