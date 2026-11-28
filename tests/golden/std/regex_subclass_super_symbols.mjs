// The Node twin of tests/golden/std/regex_subclass_super_symbols.velt.
class Wrapped extends RegExp {
  [Symbol.split](s, limit) {
    return ["<", ...super[Symbol.split](s, limit), ">"];
  }
  [Symbol.match](s) {
    const m = super[Symbol.match](s);
    return m == null ? ["none"] : m.map((x) => x.toUpperCase());
  }
  [Symbol.matchAll](s) {
    const all = [...super[Symbol.matchAll](s)];
    return all.filter((m) => m.index > 0);
  }
  [Symbol.search](s) {
    return super[Symbol.search](s) + 100;
  }
  [Symbol.replace](s, r) {
    return "[" + super[Symbol.replace](s, r) + "]";
  }
}

const w = new Wrapped("a", "g");
console.log(JSON.stringify("banana".split(w)), JSON.stringify("banana".split(w, 2)));
console.log(JSON.stringify("banana".match(w)), JSON.stringify("xyz".match(w)));
console.log([..."abca".matchAll(w)].map((m) => m.index).join(","));
console.log("banana".search(w), "xyz".search(w));
console.log("banana".replace(w, "o"), "banana".replaceAll(w, "u"));
