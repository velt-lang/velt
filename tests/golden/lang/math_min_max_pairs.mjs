// The twin of math_min_max_pairs.velt: Math.min and Math.max of every pair of zeros of both signs, equal numbers, infinities, NaN and
// the smallest and largest doubles; and of whole numbers, which the optimizer keeps as integers.
function text(x) {
  return Object.is(x, -0) ? "-0" : String(x);
}

function main() {
  const v = [0, -0, 1, -1, 1.5, NaN, Infinity, -Infinity, 5e-324, -5e-324, 1.7976931348623157e308];
  for (const a of v) {
    let line = text(a) + ":";
    for (const b of v) {
      line += " " + text(Math.min(a, b)) + "/" + text(Math.max(a, b));
    }
    console.log(line);
  }
  let sum = 0;
  for (let i = -5; i <= 5; i++) {
    for (let j = -5; j <= 5; j++) {
      sum = sum * 3 + Math.min(i, j) - Math.max(j, i);
      sum = sum % 1000003;
    }
  }
  console.log(sum, text(Math.max(-0, -0, 0)), text(Math.min(0, 0, -0)), text(Math.min(-0, NaN, 1)));
}
main();
