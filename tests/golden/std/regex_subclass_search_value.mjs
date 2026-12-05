// The Node twin of tests/golden/std/regex_subclass_search_value.velt.
class Half extends RegExp {
  [Symbol.search](s) {
    return s.length / 2;
  }
}

class Below extends Half {}

const held = new Below("x");
console.log("abc".search(new Half("x")), "abcd".search(held), "a".search(held) + 1);
console.log("xabc".search(/b/), "xabc".search(/z/), "xabc".search(new Half("b")) * 2);
const at = "hello".search(/l/);
console.log(at, "hello".slice(at));
