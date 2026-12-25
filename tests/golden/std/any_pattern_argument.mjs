// check: no leaks
// The string methods with a pattern held as `any` (#5600): a `RegExp` is one, a string is plain
// text. Before, a `RegExp` there stopped the program (`the value is not a string`).
const dash = /-/g;
const text = "-";
const s = "a-b-c";

function clean(s, p, to) {
  return s.replace(p, to);
}

function either(s, p) {
  return s.replace(p, ".") + s.split(p).length + s.replace(p, (m) => m + m);
}

function parts(s, p) {
  return s.split(p);
}

function main() {
  console.log(clean(s, dash, "_"), clean(s, text, "_"), clean(s, /b/, "[$&]"));
  console.log(parts(s, dash).join("|"), parts(s, text).length, parts(s, undefined).length);
  console.log(s.replaceAll(dash, "+"), s.replaceAll(text, "+"), s.search(dash), s.split(text, 2));
  console.log(s.replace(dash, (m, at) => m + at), s.replace(text, (m) => m + m));
  const found = s.match(dash);
  console.log(found, s.match(/(z)/), s.match(/(b)/)[1]);
  console.log(either(s, "-"), either(s, /[ac]/g));
  const o = { re: /(?<l>[a-z])-/g };
  console.log(s.replace(o.re, "$<l>+"), s.split(o.re).join("|"), o.re.lastIndex);
  for (const p of [dash, text, /c$/       ]) {
    console.log(s.replace(p, "."), s.split(p).length);
  }
}

main();
