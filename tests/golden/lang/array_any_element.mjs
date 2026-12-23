// An array literal with an element of type `any` holds it as it is, as TypeScript's `any[]` does
// (#4427): before, it was converted to the type of the other elements, and `["x", v]` with a
// number in `v` stopped the program. The `any` may be first, last, in the middle or beside a
// spread. Used where a `string[]` is expected the array is one (array_any_element_typed.velt).
const one = 1;
const str = "s";
const obj = { x: 1 };
const rest = [1, "z"];
const words = ["p", "q"];
const kept = ["x", one, "g"];

function join(v) {
  const a = ["x", v, "y"];
  return a.join("|");
}

function make(v) {
  return ["x", v];
}

function append   (xs, x) {
  xs.push(x);
  return xs;
}

function pushed() {
  const a = ["x", one];
  a.push("y");
  a.push(5);
  a[0] = obj.x;
  return a.join();
}

function walked() {
  let s = "";
  for (const e of ["x", one, obj.x]) {
    s += e + ";";
  }
  return s;
}

function assigned() {
  let a = ["x", str];
  a = ["z"];
  a.push(str);
  return a.join();
}

function isOne(v) {
  return v === 1;
}

function main() {
  console.log(join(1), join("s"), join(null), join(true));
  console.log(["x", one][1], [one, "x"][0], ["x", 2, one].join(" "), [1, str].join(" "));
  console.log(["x", ...rest].join(" "), [...words, one].join(" "), [...words, one, 2].length);
  console.log(JSON.stringify([true, null, one]), JSON.stringify(["x", 2, one, obj]));
  console.log(JSON.stringify(["x", undefined, one]), JSON.stringify(kept));
  console.log(["x", one].includes(1), ["x", one].indexOf(one), new Set(["x", one]).has(1));
  console.log(make(one).join(" "), make(one)[1], make(str)[1] === "s", isOne(make(one)[1]));
  console.log(
    ["x", str].map((s) => s.length).join(),
    ["x", str].map((s) => s.toUpperCase()).join(),
  );
  console.log(["b", str, "a"].sort().join(""), ["x", str].reduce((p, c) => p + c, ""));
  console.log(
    [1.5, one, 2].reduce((p, c) => p + c, 0),
    [1, 2].map((n) => ["x", one][n - 1]).join(),
  );
  console.log(["x", one].concat(["y"]).join(), append(["x", one], "z").join());
  const [first, second] = ["x", one];
  console.log(first, second, JSON.stringify({ xs: ["x", one] }));
  console.log(pushed(), walked(), assigned());
  const pick = words.map((w) => (w === "p" ? "x" : one));
  console.log(pick.join(" "), words.length > 5 ? "x" : one, one ?? "x");
  const dirs = ["ltr", one];
  console.log(dirs, dirs.includes(1), ["ltr", str].map((d) => d.length).join());
}

main();
