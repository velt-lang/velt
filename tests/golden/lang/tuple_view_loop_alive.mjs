// Node twin of tuple_view_loop_alive.velt: the casts are no-ops in TypeScript.
function viewOf(x) {
  return x;
}

const orig = [1, "e"];
const items = [[0, "x"], [0, "y"], viewOf(orig)];
orig[0] = 42;
for (let i = 0; i < items.length; i++) {
  items[i][0] = items[i][0] + 1;
}
orig[0] = 50;
let sum = 0;
for (let i = 0; i < items.length; i++) {
  sum += items[i][0];
}
console.log(orig[0], sum);
