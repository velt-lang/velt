// What Node prints for tests/golden/std/regex_subclass_replace_function_exact.velt: each regex is a
// RegExp, so the replacer function goes to RegExp's own steps.
class R extends RegExp {
  [Symbol.replace](s, r) {
    return "own:" + s + ":" + r;
  }
}

class Half extends RegExp {
  [Symbol.search](s) {
    return s.length / 2;
  }
}

class Holder {
  re = /c/g;
  made = new RegExp("a");
  typed = /b/;
}

const MODULE = /o/g;

function main() {
  const re = /b/g;
  console.log("abcb".replace(re, (m) => m + m));
  const alias = re;
  console.log("bob".replaceAll(alias, (m) => m.toUpperCase()));
  const made = new RegExp("c");
  console.log("abcc".replace(made, (m) => m.toUpperCase()));
  const typed = /a/;
  console.log("aba".replace(typed, (m) => "[" + m + "]"));
  const inner = () => "xbx".replace(re, (m) => "<" + m + ">");
  console.log(inner());
  console.log("foo".replace(MODULE, (m) => m.toUpperCase()));
  const h = new Holder();
  console.log("cac".replace(h.re, (m) => m + m), "aa".replace(h.made, (m) => "x"));
  console.log("bb".replace(h.typed, (m) => "y"));
  console.log("abc".replace(new R("b"), "Z"));
  const l = /l/;
  const at = "hello".search(l);
  console.log(at, "hello".slice(at), "hello".search(new Half("x")));
}

main();
