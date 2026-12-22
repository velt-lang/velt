// Node twin of any_length_read_null.velt (Node's uncaught TypeError ends it, exit code 1).
function len(x) {
  return x.length;
}
const xs = [1, 2];
console.log(len(xs));
const nothing = null;
console.log(len(nothing));
