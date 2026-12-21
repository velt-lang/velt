// Node twin of char_code_at_builds.velt: the types go, `main` is a block, and an out-of-range
// `charCodeAt` (NaN) counts as Velt's -1.

/** `s.charCodeAt(i)`, -1 where Node says NaN. */
function cc(s, i) {
  const c = s.charCodeAt(i);
  return Number.isNaN(c) ? -1 : c;
}

/** An HTML escape of a parameter's string: slices of it appended to a local. */
function escapeHtml(s) {
  let out = "";
  let last = 0;
  for (let i = 0; i < s.length; i++) {
    const c = cc(s, i);
    let rep = "";
    if (c === 38) {
      rep = "&amp;";
    } else if (c === 60) {
      rep = "&lt;";
    } else if (c === 62) {
      rep = "&gt;";
    } else if (c === 34) {
      rep = "&quot;";
    } else {
      continue;
    }
    out += s.slice(last, i) + rep;
    last = i + 1;
  }
  return last === 0 ? s : out + s.slice(last);
}

/** Every code unit as a number, joined by `+` into a new string each step. */
function units(s) {
  let out = "";
  for (let i = 0; i < s.length; i++) {
    out = out + cc(s, i).toString(16) + " ";
  }
  return out;
}

/** Each character in brackets through a template, with the slice of the unit read. */
function bracket(s) {
  let out = "";
  for (let i = 0; i < s.length; i++) {
    const c = cc(s, i);
    out = `${out}[${s.slice(i, i + 1)}:${c}]`;
  }
  return out;
}

/** The function's own string, scanned while pieces of it go to another. */
function ownCopy(n) {
  let s = "";
  for (let k = 0; k < n; k++) {
    s += "aé😀<b>";
  }
  let out = "";
  let h = 0;
  for (let i = 0; i < s.length; i++) {
    h = (h * 31 + cc(s, i)) % 1000003;
    if (cc(s, i) === 0x3c) {
      out += s.slice(i, i + 3);
    }
  }
  return `${h} ${out.length} ${out.slice(0, 12)}`;
}

/** The scanned string appended to in the loop: later reads see the new text. */
function appendsToItself(s) {
  let h = 0;
  const n = s.length;
  for (let i = 0; i < n + 4; i++) {
    h = (h * 31 + cc(s, i)) % 1000003;
    if (i < 4) {
      s += "é";
    }
  }
  return `${h} ${s.length}`;
}

/** The scanned string replaced by a slice of itself, then by a piece the loop built. */
function replacedInLoop(text) {
  let s = text;
  let built = "";
  let h = 0;
  for (let i = 0; i < 12; i++) {
    h = (h * 31 + cc(s, i)) % 1000003;
    built += s.slice(i, i + 2);
    if (i === 3) {
      s = s.slice(2);
    }
    if (i === 7) {
      s = built;
    }
  }
  return `${h} ${units(built)}`;
}

/** Two reads a step, the second one ahead, both feeding a builder. */
function pairs(s) {
  let out = "";
  for (let i = 0; i + 1 < s.length; i += 2) {
    const a = cc(s, i);
    const b = cc(s, i + 1);
    out += String.fromCharCode(b, a);
  }
  return out;
}

/** A `string | null` local scanned by index (#2223: a header's value), and one the loop sets
 * to another string part way. */
function nullable(text, flip) {
  let h = text.length > 0 ? text : null;
  if (h == null) {
    return "none";
  }
  const n = h.length;
  let hash = 0;
  let semis = 0;
  for (let i = 0; i < n; i++) {
    const c = cc(h, i);
    hash = (hash * 31 + c) % 1000003;
    if (c === 0x3b) {
      semis++;
    }
    if (flip && i === 5) {
      h = text.slice(3) + "é;é";
    }
  }
  return `${hash} ${semis}`;
}

{
  const texts = [
    "Hello <b>world</b> — a page",
    "Footer © 2026 & more \"quoted\"",
    "plain ascii text here",
    "😀 <x> 😀😀 & é",
    "<<>>&&\"\"",
    "",
  ];
  let long = "";
  for (let k = 0; k < 300; k++) {
    long += k % 7 === 0 ? "<é>" : "ab😀c";
  }
  texts.push(long);
  for (const t of texts) {
    const e = escapeHtml(t);
    console.log(e.length, e.slice(0, 60));
  }
  console.log(units("a😀é<"));
  console.log(bracket("x<é>"));
  console.log(units(long).length, bracket(long).length);
  console.log(ownCopy(3));
  console.log(ownCopy(400));
  console.log(appendsToItself("aé😀"));
  console.log(replacedInLoop("héllo 😀 wörld 😀😀"));
  console.log(units(pairs("aé😀bc😀")));
  console.log(units(pairs(long)).length);
  console.log(nullable("a=é; b=c; d=😀;e", false));
  console.log(nullable("a=é; b=c; d=😀;e", true));
  console.log(nullable(long, false), nullable(long, true), nullable("", false));
}
