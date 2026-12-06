// Node twin of tuple_view_loop_made.velt: the casts are no-ops in TypeScript.
function viewOf(x) {
  return x;
}

const orig = [1, "a"];
const items = [[0, "x"], [0, "y"], [0, "z"]];
let out = "";
for (let i = 0; i < items.length; i++) {
  if (i == 1) {
    items[2] = viewOf(orig);
    orig[0] = 42;
  }
  out += `${items[i][0]}${items[i][1]} `;
}
console.log(out);
items[2] = [7, "w"];
let sum = 0;
for (let i = 0; i < items.length; i++) {
  sum += items[i][0];
}
console.log(sum);
