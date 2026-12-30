function same(x) {
  return x;
}

function main() {
  let n = 0;
  const local = same(() => { n++; });
  const c = [];
  c.push(same("a"));
  local();
  console.log(c.shift(), n);
}
main();
