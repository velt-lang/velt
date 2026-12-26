// The set operations alone: each walks the other set's own keys, whatever maps the rest of std has.
const a = new Set(["x", "y"]);
const b = new Set(["y", "z"]);
const shown = (s) => [...s].join(",");
console.log(shown(a.union(b)), shown(a.intersection(b)), shown(a.difference(b)));
console.log(shown(a.symmetricDifference(b)), a.isSubsetOf(b), a.isSupersetOf(b), a.isDisjointFrom(b));
console.log(shown(a.union(new Map([["m", 1]]))));
