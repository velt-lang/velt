// `"k" in x` where `x` is typed as a base class or an interface and holds a subclass: a field a
// class only declares (`declare k?: T`) is there from its first assignment until a `delete`
// (#5915). A field a class defines is always there.
class Base {
  a = 1;
}
class Sub extends Base {
  b = 2;
}
class Deep extends Sub {
  g;
  h() {
    return 1;
  }
}
class Other extends Base {
  c = 5;
}

class Tagged {
  name = "t";
  id() {
    return 1;
  }
}
class Plain {
  name = "p";
  id() {
    return 1;
  }
  tag = "plain";
}

function look(x) {
  return ["a" in x, "e" in x, "b" in x, "f" in x, "g" in x, "h" in x, "z" in x].join();
}
function named(x) {
  return ["name" in x, "tag" in x].join();
}
function key(x, k) {
  return k in x;
}

const s = new Sub();
console.log(look(new Base()), look(s), look(new Deep()), look(new Other()));
s.e = null;
console.log(look(s), key(s, "e"), key(s, "f"));
s.f = undefined;
console.log(look(s), key(s, "f"));
const b = s;
delete b.e;
delete s.f;
console.log(look(b), "e" in s, "f" in s, key(s, "e"), key(s, "f"), key(s, "b"));
const d = new Deep();
d.f = "x";
console.log(look(d), "f" in d);

const t = new Tagged();
console.log(named(t), named(new Plain()));
t.tag = "x";
console.log(named(t));
delete t.tag;
console.log(named(t));
