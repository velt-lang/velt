// Node twin of object_view_concat_hint.velt.
class A {
  x = 1;
  toString() {
    return "str" + this.x;
  }
  valueOf() {
    return 40 + this.x;
  }
}
function opt(flag) {
  return flag ? new A() : undefined;
}
const o = opt(true);
const n = opt(false);
console.log(o + "", n + "", `${o}`, `${n}`, String(o));
const plain = { x: 5 };
const u = plain;
console.log(plain + "", u + "", `${plain}`, String(u));
function show(p) {
  return `${p}|` + String(p) + "|" + (p + "");
}
console.log(show(new A()), show(plain));
const list = [plain, new A()];
console.log(list + "", `${list}`, list.join());
const both = [o, plain];
console.log(`${both[0]}`, both[0] + "", `${both[1]}`);
