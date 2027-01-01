class El {
  n = 1;
}
const count = (c) => {
  if (Array.isArray(c)) {
    let all = 0;
    for (const one of c) {
      all += count(one);
    }
    return all;
  }
  return c === null || c === void 0 ? 0 : 1;
};
const f = () => [new El(), "two", [new El(), "five"]];
const g = (open) => [
  "a",
  open ? new El() : void 0,
  null,
  [],
  [["deep", void 0], 3]
];
function main() {
  console.log(
    count(f()),
    count(g(true)),
    count(g(false)),
    count(void 0),
    count([null, void 0])
  );
  const inner = ["x", [new El(), null]];
  const all = [1, inner, ["y", ["z"]]];
  console.log(count(all), all.length);
}
main();
