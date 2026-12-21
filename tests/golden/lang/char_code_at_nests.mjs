// Node twin of char_code_at_nests.velt: the types go and `main` is a block.

/** The digits of `s`, counted `rounds` times over. */
function sameString(s, rounds) {
  let n = 0;
  for (let r = 0; r < rounds; r++) {
    for (let i = 0; i < s.length; i++) {
      const c = s.charCodeAt(i);
      if (c >= 48 && c <= 57) {
        n += r + 1;
      }
    }
  }
  return n;
}

/** A hash of every line's code units, each line in its own inner loop. */
function perLine(lines) {
  let h = 5;
  for (const line of lines) {
    for (let i = 0; i < line.length; i++) {
      h = (h * 31 + line.charCodeAt(i)) % 1000000007;
    }
  }
  return h;
}

/** A hash of `s`'s code units, with `s` grown by `extra` after each inner loop. */
function grows(start, extra, rounds) {
  let s = start;
  let h = 11;
  for (let r = 0; r < rounds; r++) {
    for (let i = 0; i < s.length; i++) {
      h = (h * 131 + s.charCodeAt(i)) % 1000000007;
    }
    s = s + extra;
  }
  return h;
}

/** The units above 127 in each round, the two strings swapped after each. */
function swaps(a, b, rounds) {
  let x = a;
  let y = b;
  const out = [];
  for (let r = 0; r < rounds; r++) {
    let wide = 0;
    for (let i = 0; i < x.length; i++) {
      if (x.charCodeAt(i) > 127) {
        wide++;
      }
    }
    out.push(wide);
    const t = x;
    x = y;
    y = t;
  }
  return out.join(",");
}

/** The length of each comma-separated field of each slice of `s`, an inner `while` per slice. */
function commas(s, step) {
  const out = [];
  for (let at = 0; at < s.length; at += step) {
    const part = s.slice(at, at + step);
    let i = 0;
    let field = 0;
    while (i < part.length) {
      if (part.charCodeAt(i) == 44) {
        out.push(field);
        field = 0;
      } else {
        field++;
      }
      i++;
    }
    out.push(field);
  }
  return out.join(" ");
}

{
  const texts = ["", "a1b2", "line 123: ok", "é1日2😀3", "x".repeat(40) + "42", "日本9".repeat(12)];
  for (const s of texts) {
    console.log(s.length, sameString(s, 3), grows(s, "é", 4), grows(s, "x", 4));
  }
  console.log(perLine(["ab1", "é", "", "😀x", "plain ascii text that is long enough", "日本語"]));
  console.log(perLine(texts));
  console.log(swaps("ascii only text", "é and 日本", 5), swaps("", "😀😀", 4));
  console.log(swaps("abcdefghijklmnopqrstuvwxyz0123", "ab", 3));
  console.log(commas("a,bc,,déf,日本,😀,ghij,k", 5), commas("one,two,three,four,five,six", 8));
}
