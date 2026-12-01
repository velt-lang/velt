// Node twin of array_write_at_length_nested.velt: the same program with its types removed.
// Writes at an array's length in an inner loop, with the outer loop reading the array's length
// and last element (#4110): the length the outer loop read in front of it is read again after
// each append of the inner loop. `fs[0]` keeps `fill` a call, so `e` and `keys` are arrays the
// function is given.
function fill(e, keys, n) {
  let s = 0;
  let pos = e.length >> 1;
  for (let r = 0; r < n; r++) {
    for (let d = 0; d <= 2; d++) {
      for (let j = 0; j <= d; j++) {
        e[2 * (pos + j)] = keys[(r + j) & 3];
        e[2 * (pos + j) + 1] = keys[j];
      }
      pos = pos + d + 1;
    }
    s = s + e[e.length - 1] + e.length;
  }
  return s;
}

function main() {
  const fs = [fill];
  const e = [1, 2];
  const keys = [3, 4, 5, 6];
  console.log(fs[0](e, keys, 50), e.length);
}
main();
