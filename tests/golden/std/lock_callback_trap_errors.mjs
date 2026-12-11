// Node twin of lock_callback_trap_errors.velt: Mutex, RwLock and taskScope as plain stand-ins
// (a lock's callback runs at once with the value).
class Mutex {
  constructor(v) {
    this.v = v;
  }
  with(f) {
    return f(this.v);
  }
}
class RwLock extends Mutex {
  write(f) {
    return f(this.v);
  }
  read(f) {
    return f(this.v);
  }
}
const shared = (x) => x;
const taskScope = async (body) => body({});

class State {
  n = 0;
}

async function main() {
  const p = new Proxy([1], {
    set(t, k, v, r) {
      if (k === "zz") {
        throw new TypeError("no");
      }
      return Reflect.set(t, k, v, r);
    },
  });
  p.push(4);
  console.log(p.length);
  const m = shared(new Mutex(new State()));
  const step = (s) => {
    s.n += 1000;
  };
  function named(s) {
    s.n += 100;
  }
  m.with(step);
  m.with((v) => {
    step(v);
  });
  m.with(named);
  const rw = new RwLock(new State());
  rw.write(step);
  rw.write((v) => {
    named(v);
  });
  const seen = rw.read((v) => v.n);
  const total = await taskScope(async (scope) => {
    m.with(step);
    return m.with((v) => v.n);
  });
  console.log(m.with((v) => v.n), seen, total);
}

await main();
