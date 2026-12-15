function main() {
  const d = { t: "x", s: "r" };
  const v = d;
  console.log(typeof v);
  const rec = { a: "1", b: "2" };
  const view = rec;
  view["a"] = "changed";
  console.log(Object.keys(view).join(","), view["a"], view["b"]);
}

main();
