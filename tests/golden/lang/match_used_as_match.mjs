// `s.match(re)` of a regex without `g`: used as a match only, it is one (a group that took no part is
// `undefined`, `index`, `input`, `groups`); used as an array, it stays one.
const b = "b";
{
  const m = b.match(/(a)?b/);
  if (m) {
    console.log(m[1] === undefined, m[1] ?? "none", m.length > 1);
    console.log(m);
  }
}
const top = "http://host".match(/^(\w+):\/\/(\w+)(?::(\d+))?$/);
if (top) console.log(top[3] ?? "80", top[3] ? "port" : "noport", top.index);
function parse(url) {
  const m = url.trim().match(/^(?:(\w+):)?\/\/([^/:]+)(?::(\d+))?(\/.*)?$/);
  if (!m) return "no";
  const [, scheme, host, port = "80"] = m;
  return [scheme ?? "http", host, port, m[4] ?? "/"].join(" ");
}
function year(s) { return s.match(/(?<y>\d{4})(-(?<m>\d\d))?/)?.groups?.y; }
function month(s) { const g = s.match(/(?<y>\d{4})(-(?<m>\d\d))?/)?.groups; return g ? g.m ?? "no month" : "no date"; }
const RE = /(x)|(y)/;
class P { re = /^(-)?(\d+)$/; neg(s) { const m = s.match(this.re); return m !== null && m[1] !== undefined; } }
function loop(s) { let n = 0; for (const w of s.split(" ")) { const m = w.match(/^(\d+)(px)?$/); if (m === null) continue; n += m[2] === undefined ? 1 : 10; } return n; }
function nested(s) { const m = s.match(/(a)|(b)/); const f = () => (m && m[2] !== undefined ? "b!" : "other"); return f(); }
const PORT = /^(\w+)(?::(\d+))?$/;
function port(s) { const m = s.match(PORT); return m ? [m[1], m[2] ?? "80"].join(":") : "none"; }
// As an array: unchanged.
function arr(s) { const m = s.match(/(a)(b)/); return m ? m.slice(1).join("+") : ""; }
function arr2(s) { const m = s.match(/(a)(b)/); return m; }
function arr3(s) { const out = []; for (const t of s.match(/(a)(b)/) ?? []) out.push(t); return out.length; }
function arr4(s) { const [all, ...rest] = s.match(/(a)(b)/); return all + rest.length; }
function arr5(s) { const m = s.match(/(a)(b)/); let n = 0; for (let i = 1; i < m.length; i++) n += m[i].length; return n; }
function glob(s) { const m = s.match(/\d/g); return m ? m[1] : "none"; }
function write(s) { const m = s.match(/(a)?(b)/); m[1] = "set"; return m[1]; }
function pass(s) { const m = s.match(/(a)?(b)/); return count(m); }
function count(a) { return a.length; }
function dflt(s) { const m = s.match(/(a)?(b)/); const f = (x = m.map((t) => t).length) => x; return f(); }
async function main() {
  console.log(parse(" //h/p "), parse("s://h:1"), parse("zz"));
  console.log(year("2026-03"), year("x"), month("2026-03"), month("2026"), month("x"));
  console.log("y".match(RE)?.[1] === undefined, "y".match(RE) [2], "y".match(RE)?.[1] ?? "no x", "q".match(RE)?.[1]);
  console.log(new P().neg("-4"), new P().neg("4"), new P().neg("z"), loop("1 2px zz 3px"), nested("b"), nested("a"), nested("z"), port("h"), port("h:1"), port(""));
  console.log("b".match(/(a)?b/), "z".match(/(a)?b/));
  console.log("abc".match(/(z)?c/) .index, "abc".match(/(z)?c/)?.input, "abc".match(/c(z)?/)?.at(-1));
  const { index, groups } = "a1".match(/(?<d>\d)(?<e>x)?/); console.log(index, groups?.d, groups?.e);
  console.log(arr("ab"), arr2("ab")?.length, arr3("ab"), arr4("ab"), arr5("ab"), glob("1 2"), write("b"), pass("b"), dflt("b"));
  const v = (await Promise.resolve("k=")).match(/(\w)=(\w)?/); console.log(v?.[2], v?.[2] ?? "empty");
  const st = "xaxa".match(/x(b)?/y); console.log(st && st[1] === undefined);
}
main();
