class Bad extends Error {
  constructor(m) {
    super(m);
  }
}

class M extends Map {
  set(k, v) {
    if (v < 0) {
      throw new Bad("neg " + k);
    }
    return super.set(k, v);
  }
}

const m = new M();
m.set("a", 1);
try {
  m.set("b", -1);
} catch (e) {
  if (e instanceof Bad) {
    console.log("caught " + e.message);
  }
}
console.log(m.size, JSON.stringify([...m]));
