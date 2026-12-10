// The Node twin of tests/golden/std/class_field_over_accessor.velt: a class field named like a
// base class accessor, printed and reached through a dynamic value.
console.log(/a/g);

class G {
  get x() {
    return 1;
  }
  set x(v) {
    console.log("set G.x", v);
  }
  get y() {
    return 2;
  }
}

class H extends G {
  x = 5;
}

class K extends H {
  z = 0;
}

const h = new H();
console.log(h);
console.log([h], { h: h });
console.log("%o", h);
console.log("%O", h);
console.log(JSON.stringify(h));
console.log(Object.keys(h));
for (const k in h) {
  console.log(k);
}

const a = h;
console.log(a.x, a.y);
a.x = 7;
console.log(a.x, h.x, a);

const k = new K();
console.log(k.x, k.y, k);
k.x = 9;
console.log(k.x, k);
console.log("%o", new K());

// An object literal's getter still prints as one.
const lit = {
  get v() {
    return 3;
  },
  w: 1,
};
console.log(lit, JSON.stringify(lit), Object.keys(lit));
