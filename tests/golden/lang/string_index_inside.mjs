// Node twin of string_index_inside.velt.
function f1(s2) {
  let n = 0;
  for (let i = 0; i < s2.length; i++) {
    if ("abc".includes(s2[i])) {
      n++;
    }
  }
  return n;
}
function f2(s2) {
  let i = 0;
  while (i < s2.length && "0123".includes(s2[i])) {
    i++;
  }
  return i;
}
function f3(s2) {
  let out2 = "";
  for (let i = 0; i < s2.length; i++) {
    out2 += "[" + "xy".indexOf(s2[i]) + "]";
    i++;
    out2 += "x".includes(s2[i]) + ",";
  }
  return out2;
}
function f4(s2) {
  let out2 = "";
  const n = s2.length;
  for (let i = 0; i < n; i++) {
    let j2 = i + 1;
    out2 += "ab".includes(s2[j2]) + "|" + "ab".includes(s2[i]) + " ";
  }
  return out2;
}
function f5(s2) {
  let out2 = "";
  for (let i = 2; i < s2.length; i--) {
    if (i < -2) {
      break;
    }
    out2 += `${s2[i]}`;
  }
  return out2;
}
function f6(s2, i) {
  if (i < s2.length) {
    return `${s2[i]}`;
  }
  return "no";
}
function f7(s2) {
  let out2 = "";
  for (let i = 0; i < s2.length; i++) {
    s2 = "z";
    out2 += `${s2[i]}`;
  }
  return out2;
}
function f8(s2) {
  let out2 = "";
  let i = 0;
  const bump = () => {
    i++;
  };
  while (i < s2.length) {
    bump();
    out2 += `${s2[i]}`;
  }
  return out2;
}
function f9(s2) {
  let out2 = "";
  let i = 0;
  while (i < s2.length) {
    while (true) {
      out2 += `${s2[i]}`;
      if (++i > 4) {
        break;
      }
    }
  }
  return out2;
}
function f10(s2, t) {
  let out2 = "";
  for (let i = 0; i < s2.length; i++) {
    const s3 = t;
    out2 += `${s3[i]} ${t[i]}`;
  }
  return out2;
}
function f11(s2) {
  let out2 = "";
  for (let i = 0; i < s2.length; i += 0.5) {
    out2 += `${s2[i]}`;
  }
  return out2;
}
function f12(s2) {
  const fs = [];
  let i = 0;
  while (i < s2.length) {
    fs.push(() => `${s2[i]}`);
    i++;
  }
  return fs.map((f) => f()).join();
}
function f13(s2) {
  let i = 0;
  const r = i < s2.length ? `${s2[i]}` : `${s2[i]}`;
  return r + (i < s2.length && "a".includes(s2[i]));
}
function f14(s2, start) {
  let out2 = "";
  for (let i = start; i < s2.length; i++) {
    out2 += `${s2[i]}`;
  }
  return out2;
}
console.log(
  f1("aXbc"),
  f2("0123x"),
  f2("012"),
  f3("xyx"),
  f4("ab"),
  f5("abc"),
  f6("ab", -1),
  f6("ab", 1),
  f7("ab"),
  f8("abc"),
  f9("abc"),
  f10("abc", "x"),
  f11("ab"),
  f12("ab"),
  f13(""),
  f13("a"),
  f14("abc", -2)
);
function two(s2) {
  let r = "";
  for (let i = 0; i < s2.length; i++) {
    let op = s2[i];
    if (op === "=") {
      op += s2[i + 1];
    }
    r += op + ",";
  }
  return r;
}
function eq(s2, t) {
  let n = 0;
  for (let i = 0; i < s2.length; i++) {
    if (s2[i] === t[i]) {
      n++;
    } else if (t[i] !== s2[i]) {
      n += 100;
    }
  }
  return n;
}
console.log(two("a=b="), eq("abc", "ab"), eq("ab", "abc"), eq("a", ""));
let j = 0;
let q = "";
const s = "ab";
let out = "";
while ((q = s[j++]) !== void 0) {
  out += q;
}
console.log(out, j, (q = s[7]) === void 0, (q = s[7]) ?? "none", `${q = s[8]}`);
function pair(s2, i) {
  let p = s2[i];
  p += s2[i + 1];
  return p;
}
console.log(pair("abc", 0), pair("abc", 2), pair("abc", 1));
function ops(t) {
  let r = "";
  for (let i = 0; i < t.length; i++) {
    let op = t[i];
    if (t[i + 1] === "=") {
      op += "=";
      i++;
    }
    r += op + " ";
  }
  return r;
}
console.log(ops("a<=b=="), ops("=="));
function pairs(t) {
  let r = "";
  for (let i = 0; i + 1 < t.length; i += 2) {
    let p = t[i];
    p += t[i + 1];
    r += p + t[i + 2] + "|";
  }
  return r;
}
console.log(pairs("abcde"));
function last(t) {
  let r = "";
  for (let i = 0; i < t.length - 1; i++) {
    r += `${t[i + 1]}${t[i + 2]} `;
  }
  return r;
}
console.log(last("abc"));
function word(s2) {
  let i = 0;
  let o = "";
  while (i < s2.length && s2[i++] !== "\\") {
    o += `[${s2[i]}]${"ab".includes(s2[i])}`;
  }
  return o;
}
function step(s2) {
  let i = 2;
  const r = i < s2.length && ++i > 0 ? s2[i] : "x";
  return `${r}`;
}
function named(s2) {
  const n = s2.length;
  let out2 = "";
  {
    const s3 = "x";
    for (let i = 0; i < n; i++) {
      out2 += `${s3[i]}${"x".indexOf(s3[i])},`;
    }
  }
  return out2;
}
console.log(word("abc"), step("aaa"), named("abc"));
