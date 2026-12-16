// Node twin of closure_capture_changed_param.velt.
function apply(xs, f) {
  f(xs);
  f(xs);
}
const grid = [[1], [2, 3]];
grid.forEach((row) => {
  row.push(grid.length);
});
console.log(grid.map((r) => r.join(",")).join(" "));
const ys = [];
apply(ys, (v) => {
  v.push(ys.length);
});
console.log(ys.join(","));
