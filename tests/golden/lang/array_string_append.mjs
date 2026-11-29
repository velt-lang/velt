// Node twin of array_string_append.velt: the same program with its types removed.
class Doc {
  parts = ["", ""];
}

const shared = ["m"];
let calls = 0;

function grow(xs) {
  calls++;
  xs.push("new");
  return "g";
}

function fails() {
  throw new Error("boom");
}

function main() {
  const xs = ["", "b", "c"];
  for (let i = 0; i < 100000; i++) {
    xs[0] += "0123456789";
  }
  console.log(xs[0].length, xs[0].slice(0, 12));
  xs[1] += xs[1];
  xs[1] += xs[2] + xs[1];
  console.log(xs[1]);
  let i = 2;
  xs[i] += `${i}${xs[i]}`;
  xs[i + 0] += "+";
  console.log(xs[2]);
  xs[1] += grow(xs);
  console.log(xs[1], xs.length, calls);
  let k = 1;
  xs[k] += `${k++}`;
  console.log(xs[1], xs[2], k);
  try {
    xs[2] += fails();
  } catch (e) {
    console.log("caught", e.message, xs[2]);
  }
  const d = new Doc();
  for (let n = 0; n < 50000; n++) {
    d.parts[n % 2] += "xy";
  }
  console.log(d.parts[0].length, d.parts[1].length);
  for (let n = 0; n < 1000; n++) {
    shared[0] += "s";
  }
  console.log(shared[0].length);
}
main();
