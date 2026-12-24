// Node twin of number_index_edges.velt. Node reads `undefined` at an index that is not a whole
// number from 0 up or is past the end, and writes a property there; Velt stops with "index out
// of bounds" (caught as a panic), so for those this prints Velt's message, built from the same
// rules: a whole number from 0 up to 2^64 is compared with the length; anything else names the
// index (NaN, Infinity, -Infinity, a negative whole number), says it is not a whole number, or
// that it is out of the 64-bit range.
const NAMES = [
  "NaN", "-0", "0", "0.5", "-1", "2", "3", "2^53", "2^63-1024", "2^63", "2^64", "Infinity",
  "-Infinity",
];
const EDGES = [NaN, -0, 0, 0.5, -1, 2, 3, 2 ** 53, 2 ** 63 - 1024, 2 ** 63, 2 ** 64, Infinity, -Infinity];

// Velt's message for index `x` of an array of `len` elements, or null where it indexes.
function bad(x, len, write) {
  if (Number.isNaN(x)) return "the index is NaN";
  if (x === Infinity) return "the index is Infinity";
  if (x === -Infinity) return "the index is -Infinity";
  if (!Number.isInteger(x)) return "the index is not a whole number";
  if (x < 0) return `the index is ${x}`;
  if (x >= 2 ** 64) return "the index is out of the 64-bit range";
  if (x < len || (write && x === len)) return null;
  return `the len is ${len} but the index is ${BigInt(x)}`;
}

function report(name, x, len, write, body) {
  const why = bad(x, len, write);
  if (why !== null) {
    console.log(name, "(panic)", `index out of bounds: ${why}`);
  } else {
    console.log(name, body());
  }
}

for (let i = 0; i < NAMES.length; i++) {
  const x = EDGES[i];
  report(`read ${NAMES[i]}:`, x, 3, false, () => {
    const xs = [10, 20, 30];
    return `${xs[x]}`;
  });
  report(`write ${NAMES[i]}:`, x, 3, true, () => {
    const xs = [10, 20, 30];
    xs[x] = 7;
    return xs.join(",");
  });
  report(`string read ${NAMES[i]}:`, x, 3, false, () => {
    const ss = ["a", "b", "c"];
    return ss[x];
  });
}
