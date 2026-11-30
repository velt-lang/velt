// Node twin of array_write_at_length_detour.velt: the same program with its types removed.
// Writes at an array's length in loops that go on reading the array and its holder after the
// append (#4110): the append may move the elements (the array grows past its capacity) and
// changes the length, so every read after it sees the new storage. The optimizer keeps such an
// append in the loop and reads the header and the fields again after it (velt_opt
// invariant_reads, append_versions), so each shape here appends mid-loop, often enough to
// regrow, and reads the array and other arrays of the same object right after.
class Holder {
  xs = [1];
  ys = [100, 200, 300, 400];
  total = 0;

  // Each iteration reads xs[i - 1], writes xs[i] (an append once i reaches the length), then
  // reads ys and xs again.
  grow(n) {
    let s = 0;
    for (let i = 1; i < n; i++) {
      const prev = this.xs[i - 1];
      this.xs[i] = (prev * 2 + (i % 3)) % 1000003;
      s += this.xs[i] + this.ys[i % this.ys.length] + this.xs.length;
    }
    return s;
  }
}

// Two arrays, one appended at a computed index the loop counts up, the other read through.
function zip(a, b, n) {
  let acc = 0;
  let k = 0;
  for (let i = 0; i < n; i++) {
    if (i % 2 == 0) {
      a[k] = b[i % b.length] + i;
      k++;
    }
    acc = acc * 3 + a[k - 1] + a.length + b.length;
    acc = acc % 1000003;
  }
  return acc;
}

// Writes inside and at the length in one loop, the length read in its condition.
function fillTo(xs, n) {
  let i = 0;
  while (xs.length < n) {
    xs[xs.length] = i * i;
    if (i < xs.length) {
      xs[i] = xs[i] + 1;
    }
    i++;
  }
  return xs.join(",");
}

// Strings, appended by pointer, then read in the same iteration.
function names(n) {
  const out = ["a"];
  for (let i = 1; i < n; i++) {
    out[i] = out[i - 1] + String.fromCharCode(97 + (i % 26));
    if (out[i].length > 6) {
      out[i] = out[i].slice(3);
    }
  }
  return out.join(" ") + " " + out.length;
}

function main() {
  const h = new Holder();
  console.log(h.grow(40), h.xs.length, h.xs[39], h.xs[17]);
  console.log(h.grow(60), h.xs.length);
  const a = [];
  const b = [5, 7, 11, 13, 17];
  console.log(zip(a, b, 50), a.length, a.join(","));
  console.log(fillTo([9], 12));
  console.log(names(30));
}

main();
