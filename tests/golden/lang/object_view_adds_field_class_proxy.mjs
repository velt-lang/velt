// A view of a class's instance adds a field to it in a program that makes a proxy itself (#7208): the
// classes are known once the bodies are checked. The instance keeps the key, one of a subclass too.
class Box {
  name = "box";
}
class Sub extends Box {
  more = 1;
}
const proxy = new Proxy({ q: 1 }, {});
console.log(proxy.q);
const a = new Sub();
const v = a;
v.note = "n";
const w = a;
w.third = 3;
console.log(v.note, a.note, a.third, w.note, JSON.stringify(a));
const plain = new Box();
console.log(plain.note, JSON.stringify(plain));
