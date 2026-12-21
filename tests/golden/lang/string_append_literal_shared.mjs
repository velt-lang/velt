// Node twin of string_append_literal_shared.velt: the same program with its types removed.
// bytes take their paths.

class Box {
  text = "";
}

let mod = "";

function word(n) {
  return "w" + n;
}

function grow(n) {
  let s = "";
  for (let i = 0; i < n; i++) {
    s += "0123456789";
  }
  return s;
}

function shared() {
  let s = grow(3);
  s += "<";
  const t = s;
  s += "a" + word(1) + "ab";
  let u = t;
  u += "XY" + word(2) + "XY";
  console.log(s);
  console.log(t);
  console.log(u);
  // Both copies appended in turn, each a literal at a time.
  let a = grow(2);
  a += "..";
  let b = a;
  for (let i = 0; i < 3; i++) {
    a += "aa";
    b += "bb";
    a += "<" + word(i) + ">";
    b += "[" + word(i) + "]";
  }
  console.log(a);
  console.log(b);
}

function slices() {
  let s = grow(2);
  s += "--";
  const head = s.slice(0, 5);
  const tail = s.slice(15);
  s += "ab";
  s += "cd" + word(3) + "ef";
  console.log(head, tail, s);
}

function holders() {
  let s = grow(2);
  s += "!!";
  const xs = [s];
  const box = new Box();
  box.text = s;
  s += "s1" + word(4) + "s2";
  box.text += "b1" + word(5) + "b2";
  mod = box.text;
  mod += "m1";
  box.text += "b3";
  console.log(s);
  console.log(xs[0]);
  console.log(box.text);
  console.log(mod);
}

function shapes() {
  // Inline (short) strings.
  let s = "a";
  s += "bc";
  s += "de" + word(6);
  console.log(s);
  // A buffer holding text that is not ASCII, then ASCII literals.
  let w = grow(2);
  w += "é😀";
  w += "ok";
  w += "<" + word(7) + ">";
  console.log(w, w.length);
  // Literals of 1, 2, 32 and 33 bytes.
  let l = grow(1);
  l += "x";
  l += "yz";
  l += "abcdefghijklmnopqrstuvwxyz012345";
  l += "abcdefghijklmnopqrstuvwxyz0123456";
  l += "-" + word(8) + "abcdefghijklmnopqrstuvwxyz012345";
  console.log(l, l.length);
  // The empty string, which owns no buffer.
  let e = "";
  e += "ab";
  e += "cd";
  console.log(e);
  // One-byte literals: onto the empty string, a literal's text, and a copy of a buffer.
  let f = "";
  f += "!";
  f += "?";
  let g = "lit";
  g += "!";
  let h = grow(2);
  const k = h;
  h += "!";
  console.log(f, g, h, k);
}

shared();
slices();
holders();
shapes();
