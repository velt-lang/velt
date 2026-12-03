// Node twin of char_code_at_loops.velt: the types go, `main` is a block, and an out-of-range
// `charCodeAt` (NaN) counts as Velt's -1.

/** `s.charCodeAt(i)`, -1 where Node says NaN. */
function cc(s, i) {
  const c = s.charCodeAt(i);
  return Number.isNaN(c) ? -1 : c;
}

class Doc {
  constructor(text) {
    this.text = text;
  }

  /** The code units of the field, read in a loop. */
  sum() {
    let h = 3;
    for (let i = 0; i < this.text.length; i++) {
      h = (h * 31 + cc(this.text, i)) % 1000000007;
    }
    return h;
  }
}

/** Every code unit, forward. */
function forward(s) {
  let h = 7;
  for (let i = 0; i < s.length; i++) {
    h = (h * 31 + cc(s, i) + 2) % 1000000007;
  }
  return h;
}

/** Two reads a step: the unit and the one after it (out of range at the end). */
function pairs(s) {
  let h = 11;
  for (let i = 0; i < s.length; i++) {
    h = (h * 31 + cc(s, i) * 3 + cc(s, i + 1) + 2) % 1000000007;
  }
  return h;
}

/** Skips the units above 0x7f with `continue`; stops at the first `;`. */
function skipsAndStops(s) {
  let h = 13;
  let i = 0;
  while (i < s.length) {
    const c = cc(s, i);
    i++;
    if (c > 0x7f) {
      continue;
    }
    if (c == 59) {
      break;
    }
    h = (h * 31 + c) % 1000000007;
  }
  return h * 1000 + i;
}

/** The index of the first high surrogate, or -1: an early return from the loop. */
function firstHigh(s, from) {
  for (let i = from; i < s.length; i++) {
    const c = cc(s, i);
    if (c >= 0xd800 && c < 0xdc00) {
      return i;
    }
  }
  return -1;
}

/** Steps of 2, then back from the end. */
function strides(s) {
  let h = 17;
  for (let i = 0; i < s.length; i += 2) {
    h = (h * 31 + cc(s, i)) % 1000000007;
  }
  for (let i = s.length - 1; i >= -1; i--) {
    h = (h * 31 + cc(s, i) + 1) % 1000000007;
  }
  return h;
}

/** A step of one most of the time and a jump now and then. */
function jumps(s) {
  let h = 19;
  let i = 0;
  for (let k = 0; k < s.length; k++) {
    h = (h * 31 + cc(s, i) + 1) % 1000000007;
    i = k % 7 == 6 ? (i * 5 + 3) % (s.length + 2) : i + 1;
  }
  return h;
}

/** An inner loop over each line, started over by the outer loop at the line's start. */
function lines(s) {
  const out = [];
  let at = 0;
  while (at < s.length) {
    let j = at;
    let h = 0;
    while (j < s.length && cc(s, j) != 10) {
      h = (h * 31 + cc(s, j)) % 1000003;
      j++;
    }
    out.push(h);
    at = j + 1;
  }
  return out.join(" ");
}

/** The string reassigned in the loop: from the next round on, the loop reads the other one. */
function reassigned(a, b) {
  let s = a;
  let h = 23;
  for (let i = 0; i < 40; i++) {
    h = (h * 31 + cc(s, i) + 1) % 1000000007;
    if (i == 9) {
      s = b;
    }
    if (i == 19) {
      s = a.slice(1);
    }
  }
  return h;
}

/** The string reassigned by a closure the loop calls: its next reads are of the other one. */
function viaClosure(wide, other) {
  let s = wide;
  let out = "";
  const swap = () => {
    s = other;
  };
  for (let k = 0; k < 12; k++) {
    const i = 6 + (k >> 1);
    out += cc(s, i) + ",";
    if (k == 4) {
      swap();
    }
  }
  return out;
}

/** The string reassigned by a nested function the loop calls. */
function viaNested(wide, other) {
  let s = wide;
  let out = "";
  function swap() {
    s = other;
  }
  for (let k = 0; k < 12; k++) {
    const i = 6 + (k >> 1);
    out += cc(s, i) + ",";
    if (k == 4) {
      swap();
    }
  }
  return out;
}

/** The string reassigned by a `forEach` callback inside the loop. */
function viaCallback(wide, other) {
  let s = wide;
  let out = "";
  for (let k = 0; k < 12; k++) {
    const i = 6 + (k >> 1);
    out += cc(s, i) + ",";
    if (k == 4) {
      [1].forEach(() => {
        s = other;
      });
    }
  }
  return out;
}

/** A closure that prepends to the string: the units the loop reads move. */
function viaPrepend(wide, other) {
  let s = wide;
  let out = "";
  const grow = () => {
    s = other + s;
  };
  for (let k = 0; k < 12; k++) {
    const i = 6 + (k >> 1);
    out += cc(s, i) + ",";
    if (k == 4) {
      grow();
    }
  }
  return out;
}

/** The string appended to in the loop, as it is read. */
function appended(start, pieces) {
  let s = start;
  let h = 29;
  for (let i = 0; i < 60; i++) {
    h = (h * 31 + cc(s, i) + 1) % 1000000007;
    s += pieces[i % pieces.length];
  }
  return h * 1000 + s.length;
}

/** Each word from its second unit: a loop entered again over another string starts over. */
function fromOne(words) {
  let h = 37;
  for (const w of words) {
    for (let i = 1; i < w.length; i++) {
      h = (h * 31 + cc(w, i)) % 1000000007;
    }
  }
  return h;
}

/** A string of the function's own, reassigned in the loop to one of other widths. */
function ownReassigned(n) {
  let s = "日".repeat(n);
  let h = 41;
  for (let i = 0; i < 2 * n; i++) {
    h = (h * 31 + cc(s, i) + 1) % 1000000007;
    if (i == 2) {
      s = "abcdefghijklmnopqrstuvwxyz".slice(0, 2 * n);
    }
    if (i == n) {
      s = "😀".repeat(n);
    }
  }
  return h;
}

/** Another word each step, read at the step's index: the loop's string changes every time. */
function rotating(words) {
  let h = 43;
  for (let k = 0; k < 12; k++) {
    const w = words[k % words.length];
    h = (h * 31 + cc(w, k) + 1) % 1000000007;
  }
  return h;
}

/** The index moves every other step: a read of the unit it read the step before. */
function stutter(s) {
  let h = 47;
  let i = 0;
  for (let k = 0; k < 2 * s.length + 2; k++) {
    h = (h * 31 + cc(s, i) + 1) % 1000000007;
    i += k % 2;
  }
  return h;
}

/** `charCodeAt` mixed with `codePointAt`, `[i]` and `at` in one loop. */
function mixed(s) {
  let h = 31;
  for (let i = 0; i < s.length; i++) {
    const p = s.codePointAt(i) ?? -1;
    const piece = s[i];
    const last = s.at(-1 - (i % 3)) ?? "";
    h = (h * 31 + cc(s, i) + p + piece.length * 7 + cc(last, 0)) % 1000000007;
  }
  return h;
}

{
  const hi = String.fromCharCode(0xd83d);
  const lo = String.fromCharCode(0xde00);
  const pieces = ["é", "日本", "😀", "a", hi + "x", "y" + lo, lo + hi, "𝄞z", ";", "\n"];
  let heap = "";
  for (let i = 0; i < 300; i++) {
    heap += pieces[(i * 7) % pieces.length];
  }
  const literal = "naïve café — 日本語のテキスト 😀🎉 𝄞; and ASCII past the stride\nof breadcrumbs: naïve café 😀🎉 𝄞";
  const short = "é😀" + hi;
  const strings = [heap, literal, short, heap.slice(3), heap.slice(5, 200), literal.slice(1), lo, ""];
  for (const s of strings) {
    console.log(
      s.length,
      forward(s),
      pairs(s),
      skipsAndStops(s),
      firstHigh(s, 0),
      firstHigh(s, 7),
      strides(s),
      jumps(s),
      stutter(s),
      mixed(s),
    );
    console.log(lines(s));
    console.log(new Doc(s).sum(), reassigned(s, literal), appended(s, pieces));
  }
  const words = ["ab", "日本語", "x", "😀😀", "é", "abc", "日日日", "z"];
  console.log(fromOne(words), ownReassigned(6), ownReassigned(9));
  console.log(viaClosure("é".repeat(40), "日本"), viaClosure("ab😀cdé😀日本語テキスト", "😀é😀é😀é😀é😀é"));
  const swaps = [
    ["é".repeat(40), "日本"],
    ["ab😀cdé😀日本語テキスト", "😀é😀é😀é😀é😀é"],
    ["日本語".repeat(9), "é中"],
  ];
  for (const [a, b] of swaps) {
    console.log(viaNested(a, b), viaCallback(a, b), viaPrepend(a, b));
  }
  const wide = ["日本語".repeat(5), "abcdefghij".repeat(2), "😀é".repeat(6), "é".repeat(15)];
  console.log(rotating(wide), rotating([wide[1], wide[0]]), rotating([wide[2], wide[3], wide[1]]));
}
