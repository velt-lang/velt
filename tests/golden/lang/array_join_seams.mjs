// Node twin of array_join_seams.velt: the same program with its types removed.
function show(s) {
  let out = "";
  for (let i = 0; i < s.length; i++) {
    out += s.charCodeAt(i).toString(16) + " ";
  }
  return `${s.length} ${s.codePointAt(0)} ${out}`;
}

function main() {
  const hi = String.fromCharCode(0xd83d);
  const lo = String.fromCharCode(0xde00);
  const cases = [
    [],
    ["one"],
    ["a", "b", "c"],
    [hi, lo],
    ["x" + hi, lo + "y"],
    [hi, hi, lo],
    ["日本", "語", "😀"],
    ["long piece number one, past the inline size", "and two", "🎉"],
  ];
  const seps = [",", "", hi, lo, "--" + lo];
  for (const c of cases) {
    for (const sep of seps) {
      const j = c.join(sep);
      console.log(show(j), [...j].length);
    }
  }
}
main();
