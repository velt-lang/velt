// Node twin of array_write_at_length_loops.velt: the same program with its types removed.
// Writes at an array's length inside loops (#1526, #4037): the loop runs on after the append,
// in the same iteration and the next ones, as Node's does. The optimizer moves a loop whose
// write may append into a copy at the first append (velt_opt append_versions), so each shape
// here takes that path mid-loop: the rest of the iteration, inner loops after it, an outer
// loop's next run of the inner loop, reads of the length and of the new element after it,
// `break` and `continue` around it, and element types stored in place and by pointer.
class Point {
  x = 0;
  constructor(x) {
    this.x = x;
  }
}

class Pool {
  data = [];
  count = 0;
  // The slot after the last is written at the length: an append, then in-place writes once
  // it is there.
  set(i, v) {
    this.data[i] = v;
    if (i >= this.count) {
      this.count = i + 1;
    }
  }
}

// Moves a[from .. to) to a[from + 1 .. to + 1); its first write is at the length when `to` is.
function shiftRight(a, from, to) {
  for (let i = to; i > from; i--) {
    a[i] = a[i - 1];
  }
}

// A base64-like encoder writing out[o++] past a presized buffer: the last groups append.
function encode(src, out) {
  let o = 0;
  for (let i = 0; i + 2 < src.length; i += 3) {
    const n = (src[i] << 16) | (src[i + 1] << 8) | src[i + 2];
    out[o++] = (n >> 18) & 63;
    out[o++] = (n >> 12) & 63;
    out[o++] = (n >> 6) & 63;
    out[o++] = n & 63;
  }
  return o;
}

function main() {
  // Appends on some iterations only, the rest of the iteration reading what it wrote.
  const xs = [0, 0, 0];
  let sum = 0;
  for (let i = 0; i < 8; i++) {
    xs[i] = i * 10;
    sum = sum * 3 + xs[i] + xs.length;
  }
  console.log(xs.join(","), xs.length, sum);

  // Two writes per iteration, either of which may append, and an inner loop after them.
  const ys = [1];
  let acc = 0;
  for (let i = 0; i < 6; i++) {
    ys[2 * i] = i;
    ys[2 * i + 1] = -i;
    for (let j = 0; j < ys.length; j++) {
      acc += ys[j] * (j + 1);
    }
  }
  console.log(ys.join(","), acc);

  // The append in an inner loop: the outer loop's next run starts over in the inner loop.
  const rows = [];
  for (let r = 0; r < 4; r++) {
    const row = [];
    for (let c = 0; c <= r; c++) {
      row[c] = r * 10 + c;
    }
    rows[r] = row;
  }
  console.log(rows.map((row) => row.join(" ")).join(" | "), rows.length);

  // `continue` before the write and `break` after it.
  const zs = [];
  for (let i = 0; i < 100; i++) {
    if (i % 3 == 1) {
      continue;
    }
    zs[zs.length] = i;
    if (zs.length == 7) {
      break;
    }
  }
  console.log(zs.join(","));

  // Strings and objects: appended by pointer, then read in the same iteration.
  const names = ["a"];
  const pts = [];
  for (let i = 0; i < 4; i++) {
    names[i] = names[i == 0 ? 0 : i - 1] + i;
    pts[i] = new Point(i * 2);
    console.log(names[i], pts[i].x, names.length, pts.length);
  }

  // A write in a field's array through a method in a loop.
  const pool = new Pool();
  for (let i = 0; i < 5; i++) {
    pool.set(i, i + 100);
    pool.set(i, pool.data[i] + 1);
  }
  console.log(pool.data.join(","), pool.count);

  // The shift whose first write appends, then writes in place.
  const keys = [1, 2, 3, 4];
  shiftRight(keys, 1, keys.length);
  keys[1] = 9;
  console.log(keys.join(","), keys.length);
  shiftRight(keys, 0, 2);
  console.log(keys.join(","), keys.length);

  // The encoder: in place while the buffer lasts, appends after.
  const src = [];
  for (let i = 0; i < 12; i++) {
    src.push((i * 37 + 11) & 255);
  }
  const out = [0, 0, 0, 0, 0, 0];
  const n = encode(src, out);
  console.log(n, out.length, out.join(","));
}

main();
