
const top = (a, b = 1) => b;
const wrap = (x, label = "v") => `${label}:${x}`;
const opt = (x, y) => y ?? x;

function local() {
  const base = 10;
  const add = (x, n = base) => `${x}+${n}`;
  console.log(add("a"), add("b", 2));
  const pair = (x, y = x) => [x, y];
  console.log(pair(1), pair(1, 2));
}

function main() {
  console.log(top(1, undefined), top(1), top("s", 5));
  console.log(wrap(3), wrap(true, "b"));
  console.log(opt(1), opt(1, 2));
  local();
}

main();
