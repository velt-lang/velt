// An accessor that throws, read or written through an interface value converted by shape to
// another interface (no `extends` between them): the converted value's getter and setter throw
// what the original's do, as its methods do, and `catch` sees it, as on Node. Getter only, setter
// only, both, converted twice, with the members in another order, and a class and a literal.
function limited(limit) {
  return {
    who() {
      return "w";
    },
    get v() {
      if (limit < 0) {
        throw new Error("v " + limit);
      }
      return limit;
    },
    get w() {
      return 0;
    },
    set w(x) {
      if (x > limit) {
        throw new Error("w " + x);
      }
    },
  };
}
function wide(w) {
  return w.v;
}
function tryWide(b) {
  try {
    console.log("wide", wide(b));
  } catch (e) {
    console.log("wide caught", e.message);
  } finally {
    console.log("wide done");
  }
}

class Strict {
  first = "f";
  n = 0;
  w = 0;
  who() {
    return "class";
  }
  get v() {
    if (this.n < 0) {
      throw new Error("read " + this.n);
    }
    return this.n;
  }
  set v(x) {
    if (x > 5) {
      throw new RangeError("write " + x);
    }
    this.n = x;
  }
}
function literal() {
  let n = 0;
  return {
    first: "g",
    w: 1,
    who() {
      return "literal";
    },
    get v() {
      if (n < 0) {
        throw new Error("literal read " + n);
      }
      return n;
    },
    set v(x) {
      if (x > 5) {
        throw new RangeError("literal write " + x);
      }
      n = x;
    },
  };
}
function bump(w) {
  w.v = w.v + 4;
  return w.v;
}
function caught(what, f) {
  try {
    f();
    console.log(what, "ok");
  } catch (e) {
    console.log(what, e instanceof RangeError, e.message);
  }
}

// Setter only, and getter only, beside fields that never throw.
class Gauge {
  tag = "gauge";
  who() {
    return "G";
  }
  at = 1;
  get level() {
    return this.at;
  }
  set level(x) {
    if (x > 2) {
      throw new Error("level " + x);
    }
    this.at = x;
  }
}
class Sensor {
  tag = "sensor";
  who() {
    return "S";
  }
  reads = 0;
  get level() {
    this.reads++;
    if (this.reads > 1) {
      throw new TypeError("worn out");
    }
    return this.reads;
  }
  set level(x) {
    this.reads = x;
  }
}
function raise(l, by) {
  l.level += by;
  return l.level;
}

// Converted twice: `Both` to `Value` to `Only`.
function only(o) {
  o.v = o.v - 1;
  return o.v;
}
function through(w) {
  return only(w);
}

// `get v()` and `set v(x)` members of an interface fill a field of the other.
class Accessors {
  n = 0;
  extra() {
    return "x";
  }
  who() {
    return "members";
  }
  get v() {
    if (this.n === 4) {
      throw new TypeError("four");
    }
    return this.n;
  }
  set v(x) {
    if (x > 5) {
      throw new RangeError("set " + x);
    }
    this.n = x;
  }
}
function put(f, x) {
  f.v = x;
}
function look(r) {
  return r.v;
}

// Written only through the last interface of a chain.
class Deep {
  q = 0;
  r = 0;
  at = 0;
  who() {
    return "deep";
  }
  get p() {
    return this.at;
  }
  set p(x) {
    if (x < 0) {
      throw new RangeError("negative " + x);
    }
    this.at = x;
  }
}
function last(c, x) {
  c.p = x;
}
function middle(b, x) {
  last(b, x);
}

function main() {
  console.log("start");
  tryWide(limited(3));
  tryWide(limited(-1));
  caught("w", () => {
    limited(1).w = 2;
  });

  const boths = [new Strict(), literal()];
  for (const b of boths) {
    console.log(b.who(), bump(b));
    caught("bump", () => {
      bump(b);
    });
    console.log("after", b.v);
    for (let i = 0; i < 4; i++) {
      console.log("through", through(b));
    }
    caught("through", () => {
      through(b);
    });
    caught("again", () => {
      console.log(b.v);
    });
  }

  const g = new Gauge();
  const sinks = [g, new Sensor()];
  for (const s of sinks) {
    caught(s.tag, () => {
      console.log(s.tag, raise(s, 1));
    });
    caught(s.tag, () => {
      console.log(s.tag, raise(s, 1));
    });
  }
  console.log(g.at);

  const acc = new Accessors();
  const m = acc;
  console.log(m.who(), look(m));
  for (const x of [3, 9, 4]) {
    caught("put", () => {
      put(m, x);
    });
    caught("look", () => {
      console.log(look(m));
    });
  }
  console.log(acc.n);

  const deep = new Deep();
  const a = deep;
  middle(a, 3);
  caught("deep", () => {
    middle(a, -2);
  });
  console.log(deep.at);
}
main();
