// The keys of fields a class only declares, in a program where a `Proxy` may stand for its
// instances: one that is deleted is no key any more and comes last when it is set again, as
// without the proxy, which is never made(#5909).
class Base {
  a = 1;

}
class Sub extends Base {
  b = 2;

}

function wrap(t) {
  return new Proxy(t , {});
}
export function never(x) {
  wrap(x);
}
if(performance.now() < 0) {
  never(null);
}

const s = new Sub();
console.log(Object.keys(s).join(), "d" in s);
s.f = "f";
s.d = 4;
s.e = null;
console.log(Object.keys(s).join(), "d" in s, JSON.stringify(s));
delete s.d;
console.log(Object.keys(s).join(), "d" in s, s.d, JSON.stringify(s));
s.d = 5;
console.log(Object.keys(s).join(), "d" in s, JSON.stringify(s));
const b = s;
delete b.e;
delete b.e;
console.log(Object.keys(b).join(), "e" in s, s);
b.e = 6;
s.d = undefined;
const keys = [];
for(const k in s) {
  keys.push(k);
}
console.log(keys.join(), { ...s });
