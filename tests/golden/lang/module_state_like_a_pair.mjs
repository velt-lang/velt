// Node twin of module_state_like_a_pair.velt.
class Live {
  static count = 0;
}
const held = { at: [1, 2] };
const cast = held;
let n = 0;
function up() {
  return ++n;
}
function shared(p) {
  p[0] += 10;
  return p;
}
function main() {
  const pairs = [
    [3, 4],
    [5, 6],
  ];
  const same = shared(pairs[0]);
  same[1] = 7;
  const any = pairs[1];
  any[0] = 8;
  console.log(same === pairs[0], pairs, n);
}
console.log(up(), cast.at[0]);
main();
console.log(up(), n);
