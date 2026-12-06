function f(v) {
  const a = ["x", v, "y"];
  return a.join("|");
}

function g(v) {
  const a = [1, v, 3];
  a.push("four");
  return a.length;
}

function h(v, w) {
  const a = [true, v, w];
  return JSON.stringify(a);
}

function main() {
  console.log(f(1));
  console.log(f("s"));
  console.log(f(null));
  console.log(g({ k: 1 }));
  console.log(h(2, "z"));
  const b = [v1(), "q"];
  console.log(b.length, typeof b[0]);
}

function v1() {
  return 5;
}

main();
