// Node twin of closure_capture_changed_string.velt.
function main() {
  const strs = [["a"], ["b"]];
  strs.forEach((row) => {
    row.push(strs[0][0]);
  });
  console.log(strs);
  const t = [["x"], ["y"]];
  t.forEach((row) => {
    const s = t[0][0];
    row.push(s);
  });
  console.log(t);
  const names = [["p", null], ["q"]];
  names.forEach((row, i) => {
    const first = names[0][1];
    row.push(first ?? `n${i}`, names[i][0]);
  });
  console.log(names);
}

main();
