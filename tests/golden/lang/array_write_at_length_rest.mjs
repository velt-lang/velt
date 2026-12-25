// Node twin of array_write_at_length_rest.velt: the same program with its types removed.
// Writes at an array's length where the optimizer copies only what follows them (#5895): in a
// loop too large to copy whole, and in functions without a loop. After the append the rest of the
// iteration, or of the function, runs on with the array as it is then.
class Tables {
  m = [];
  a = [];
  names = [];

  // Twelve writes in a row, each of which may be the one at the length.
  put(o, x, y, z) {
    const m = this.m;
    m[o] = (1 - (y * y + z * z)) * 2;
    m[o + 1] = x * y - z;
    m[o + 2] = x * z + y;
    m[o + 3] = x;
    m[o + 4] = x * y + z;
    m[o + 5] = (1 - (x * x + z * z)) * 3;
    m[o + 6] = y * z - x;
    m[o + 7] = y;
    m[o + 8] = x * z - y;
    m[o + 9] = y * z + x;
    m[o + 10] = (1 - (x * x + y * y)) * 4;
    m[o + 11] = z;
    this.a[Math.trunc(o / 12)] = m[o] + m[o + 5] + m[o + 10] + m.length;
  }

  // The same work inlined several times into one loop, over tables partly filled.
  all(order) {
    let seen = 0;
    for (const s of order) {
      this.put(s * 12, s + 1, s + 2, s + 3);
      if (s % 3 === 0) {
        this.put(s * 12, s + 4, s + 5, s + 6);
      }
      this.names[s] = `t${s}:${this.m.length}`;
      if (s % 5 === 4) {
        continue;
      }
      this.put(s * 12, s + 7, s, 1);
      seen += this.m.length + this.a.length;
      if (seen > 1e6) {
        break;
      }
    }
    return seen;
  }
}

// Two arrays read and written in turn, no loop: each write may append, to either array. The value
// is computed from what the writes before it left.
function weave(a, b, i) {
  a[i] = i;
  b[i] = a[i] + a.length;
  a[i + 1] = b[i] * 2;
  b[i + 1] = a[i + 1] + b.length;
  a[i + 2] = a[i] + b[i + 1];
  b[i + 2] = a[i + 2] + a.length + b.length;
  return a[i] + a[i + 1] + a[i + 2] + b[i + 2];
}

class Holder {
  xs;
  constructor(xs) {
    this.xs = xs;
  }
}

// One array in two objects: an append through one is seen through the other.
function same(a, b, i) {
  a.xs[i] = `a${b.xs.length}`;
  b.xs[i + 1] = `b${a.xs.length}`;
  a.xs[i + 2] = b.xs[i] + a.xs[i + 1];
  return `${a.xs.length} ${b.xs.length} ${b.xs[i + 2]}`;
}

function main() {
  const t = new Tables();
  // The second run finds every slot, the third appends after a few.
  console.log(t.all([0, 1, 2, 3, 4, 5, 6, 7]));
  console.log(t.m.length, t.a.join(" "));
  console.log(t.all([7, 3, 0, 4]), t.names.join(" "));
  t.m.length = 90;
  t.a.length = 7;
  console.log(t.all([6, 2]), t.m.length);
  t.m.length = 77;
  t.a.length = 5;
  t.names.length = 6;
  console.log(t.all([1, 5, 6, 7]), t.m.join(" "));
  console.log(t.a.join(" "), t.names.join(" "));

  // Every mix of how many slots each array has.
  for (let n = 0; n < 4; n++) {
    for (let k = 0; k < 4; k++) {
      const a = [9, 9, 9, 9, 9].slice(0, 2 + n);
      const b = [8, 8, 8, 8, 8].slice(0, 2 + k);
      console.log(weave(a, b, 2), a.join(","), b.join(","));
    }
  }
  const names = ["x"];
  const [p, q] = [new Holder(names), new Holder(names)];
  console.log(same(p, q, 1), same(p, q, 2), p.xs.join(","));
  console.log(same(q, p, 0), q.xs.join(","));
}

main();
