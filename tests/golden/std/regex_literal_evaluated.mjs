// A regular expression literal in a function: compiled once, and a new object each time it runs, as in Node.
function fresh()         { return /a(b)?c/g; }
function slash(s        )          { return /^[a-z][a-z0-9+.-]*:|^\/\//i.test(s); }
function flagged()         { return new RegExp("a(b)?c", "gi"); }
function bad(n        )         { try { return new RegExp("(" + "x".repeat(n)).source; } catch (e) { return (e         ).name; } }
function badLit()         { try { return new RegExp("(?<n", "g").source; } catch (e) { return (e         ).name; } }
function named()         { return /(?<year>\d{4})-(?<m>\d\d)/; }
function main() {
  const a = fresh(); const b = fresh();
  console.log(a === b, a.lastIndex, b.lastIndex, a.source, a.flags, a.global);
  console.log(a.test("abcabc"), a.lastIndex, b.lastIndex);
  b.lastIndex = 1; console.log(a.lastIndex, b.lastIndex, b.exec("abcabc")?.index, fresh().lastIndex);
  for (const s of ["http://x", "//x", "/x", "HTTP:", "", "1a:"]) console.log(s, slash(s));
  console.log(flagged().flags, flagged().test("ABC"), flagged().source, fresh().test("ABC"));
  console.log(bad(3), bad(0), badLit(), badLit());
  for (let i = 0; i < 3; i++) { const m = named().exec("on 2024-0" + (i + 1)) ; console.log(m[1], m.groups .m, m.index); }
  const list = [1, 2, 3].map(() => /x/y); list[0].lastIndex = 2; console.log(list.map((r) => r.lastIndex), list[0] === list[1]);
  console.log("a-b-c".replace(/-/g, "+"), "a-b-c".replace(/-/, "+"), "a, b;c".split(/\s*[,;]\s*/), "xaxb".match(/x./g), [..."a1b2".matchAll(/[a-z](\d)/g)].map((m) => m[1]), "abc".search(/c/));
  const copy = new RegExp(fresh()); copy.lastIndex = 5; console.log(copy.source, copy.flags, copy.lastIndex, new RegExp(fresh(), "i").flags);
  const mk = (p        , f        ) => new RegExp(p, f); console.log(mk("q+", "").test("aqq"), mk("q+", "g").flags, mk("q+", "").flags, mk("Q+", "i").test("aqq"), mk("q+".slice(0, 1), "").source);
  const s = "aaa"; let n = 0; const g = /a/g; while (g.test(s)) n++; console.log(n, g.lastIndex);
  let k = 0; for (let i = 0; i < 2000; i++) { if (/a+b$/.test("x".repeat(i % 50) + "aab")) k++; if (/^\w+@\w+\.\w+$/.test(i % 2 ? "me@x.org" : "me")) k++; } console.log(k);
  console.log(/é+/u.test("caféé"), /\u{1F600}/u.test("x😀"), /./g.exec("😀") [0].length, new RegExp("").source, new RegExp("a/b").source, String(/a\/b/g));
  const e = new RegExp(/a\/b/g, ""); const h = new RegExp(/a/, "gy"); const o = new RegExp(/A/g, "i"); console.log(e.global, e.flags, e.source, h.global, h.sticky, h.flags, o.global, o.test("xa"), o.source);
  for (let i = 0; i < 3; i++) { const q = new RegExp("a/b\n[/]", "yg"); console.log(q.source, q.flags, q.global, q.sticky, q.lastIndex); q.lastIndex = 7; }
  for (let i = 0; i < 2; i++) console.log(/ü\/[^/]é/u.source, new RegExp("", "g").source, new RegExp("", "g").flags, String(/[/]\//gi));
}
main();
