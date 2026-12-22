// Node twin of any_object_extra_keys_after_write.velt: its .out is this program's output.

class C {
  a = 1;
  b = "cb";
  m() {
    return "m" + this.b;
  }
  get g() {
    return 7;
  }
}

function pass(x) {
  return x;
}

const c = new C();
const t = pass(c);
console.log(t.b, t.m(), t.g, "m" in t, "g" in t);
t.x = 1;
console.log(t.b, t.g, "m" in t, "g" in t, t.m());
const s = Object.create(null);
s.a = 1;
s.b = 2;
const u = pass(s);
u.c = 3;
s.later = 4;
console.log(u.b, u.c, u.later);
console.log(delete u.b, u.b, "b" in u, u.later);
