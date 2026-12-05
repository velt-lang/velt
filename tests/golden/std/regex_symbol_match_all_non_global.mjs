// The Node twin of tests/golden/std/regex_symbol_match_all_non_global.velt.
function show(ms) {
  return JSON.stringify(ms.map((m) => [m.index, m[0], m[1] ?? "-"]));
}

const re = /a(b)?/;
console.log(show([...re[Symbol.matchAll]("xabyab")]), re.lastIndex);
console.log(show([...re[Symbol.matchAll]("xyz")]));
const sticky = /a/y;
sticky.lastIndex = 1;
console.log(show([...sticky[Symbol.matchAll]("aab")]), sticky.lastIndex);
console.log(show([...sticky[Symbol.matchAll]("bab")]), sticky.lastIndex);

class Logged extends RegExp {
  exec(s) {
    console.log("exec of", s);
    return super.exec(s);
  }
}

const logged = new Logged("b+");
console.log(show([...logged[Symbol.matchAll]("abbcb")]));
const g = /a/g;
console.log(show([...g[Symbol.matchAll]("aba")]), g.lastIndex);
