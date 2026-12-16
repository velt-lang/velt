class Cell {
  st = "ready";
  v;
  constructor(v) {
    this.v = v;
  }
}

function show(label, s) {
  switch (s.state) {
    case "ready":
      console.log(label, "ready", s.value + 1);
      break;
    case "idle":
      console.log(label, "idle", s.value);
      break;
  }
}

const c1 = new Cell(1);
const a = {
  get state() {
    return c1.st;
  },
  get value() {
    return c1.v;
  },
  reset() {
    c1.st = "idle";
    c1.v = null;
  },
};
console.log("const", a.state, a.value);
a.reset();
console.log("const", a.state, a.value);

const c2 = new Cell(2);
let b = null;
b = {
  get state() {
    return c2.st;
  },
  get value() {
    return c2.v;
  },
  reset() {
    c2.st = "idle";
    c2.v = null;
  },
};
console.log("let", b.state, b.value);
b.reset();
console.log("let", b.state, b.value);

function local() {
  const c3 = new Cell(3);
  const s = {
    get state() {
      return c3.st;
    },
    get value() {
      return c3.v;
    },
    reset() {
      c3.st = "idle";
      c3.v = null;
    },
  };
  show("local", s);
  s.reset();
  console.log("local", s.state, s.value);
}
local();

const c4 = new Cell(4);
function withDefault(
  s = {
    get state() {
      return c4.st;
    },
    get value() {
      return c4.v;
    },
    reset() {
      c4.st = "idle";
      c4.v = null;
    },
  },
) {
  show("default", s);
  s.reset();
  show("default", s);
}
withDefault();

function made(c) {
  return {
    get state() {
      return c.st;
    },
    get value() {
      return c.v;
    },
    reset() {
      c.st = "idle";
      c.v = null;
    },
  };
}
const r = made(new Cell(5));
show("result", r);
r.reset();
show("result", r);

class Holder {
  s = {
    get state() {
      return c6.st;
    },
    get value() {
      return c6.v;
    },
    reset() {
      c6.st = "idle";
      c6.v = null;
    },
  };
}
const c6 = new Cell(6);
const h = new Holder();
show("field", h.s);
h.s.reset();
show("field", h.s);
