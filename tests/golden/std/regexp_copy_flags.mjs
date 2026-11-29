// `new RegExp(re, flags)` with other flags than `re`'s (#3817): where only `d`, `g` or `y` differ
// the copy shares `re`'s compiled program (the copy `split` and `matchAll` run on); where `i`,
// `m`, `s`, `u` or `v` differ it is compiled with them. Either way it matches with its own flags,
// keeps the group names, starts at `lastIndex` 0 and checks the flags as JavaScript does.
const re = /(?<word>a+)(.)/g;
re.lastIndex = 2;
const sticky = new RegExp(re, "y");
console.log(sticky.flags, sticky.lastIndex, sticky.exec("xaab"), sticky.exec("aab")?.groups?.word);
const all = new RegExp(re, "dg");
const m = all.exec("baa!");
console.log(all.flags, m?.index, m?.groups?.word, all.lastIndex);
const caseless = new RegExp(re, "gi");
console.log(caseless.test("AAb"), re.test("AAb"), new RegExp(caseless, "g").test("AAb"));
console.log(new RegExp(/^b/, "m").test("a\nb"), new RegExp(/^b/m, "").test("a\nb"));
console.log(new RegExp(/a.b/, "s").test("a\nb"), new RegExp(/a.b/s, "g").test("a\nb"));
console.log("x-y_z".split(new RegExp(/[-_]/g, "y")), [..."a1b22".matchAll(new RegExp(/\d+/, "g"))].length);
for (const flags of ["gg", "yq", "uv"]) {
    try {
        new RegExp(re, flags);
        console.log("no error", flags);
    }
    catch (e) {
        console.log(e.message);
    }
}
