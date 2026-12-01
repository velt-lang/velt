// A boolean's text in Velt (#2196): `String(b)`, templates, `toString`, `+`, an optional
// boolean, a boolean held as `any`, and what `console.log` and `inspect` print of one.
function flip(b) {
  return !b;
}

const t = true;
const f = flip(t);
console.log(String(t), String(f), t.toString(), f.toString());
console.log(`${t}|${f}|${t && f}|${t || f}`);
console.log("t=" + t + ", f=" + f, t + "" + f);
const strs = [String(t), `${f}`, "" + t];
console.log(strs.join(" "), strs[0].length, strs[1].length);
let acc = "";
for (let i = 0; i < 4; i++) {
  acc += i % 2 == 0;
  acc += `${i > 1}`;
}
console.log(acc, acc.length);
const maybe = f ? null : t;
console.log(`${maybe}`, String(maybe));
const none = f ? true : undefined;
console.log(`${none}`, String(none));
const a = f;
console.log(String(a), `${a}`, a + "!", a.toString());
console.log(t, f, [t, f], { t, f });
console.log(String([t, f]), `${[f, t]}`);
console.log(String(t) === "true", `${f}` === "false", (t + "").length);
