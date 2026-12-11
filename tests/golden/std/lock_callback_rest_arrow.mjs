// Node twin of lock_callback_rest_arrow.velt: Mutex and RwLock as plain stand-ins (a lock's
// callback runs at once with the value).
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

function count(...xs) {
  return xs.length;
}

function main() {
  const m = new Mutex([1, 2]);
  console.log(m.with((...xs) => xs.length));
  const f = (...xs) => xs.length;
  console.log(m.with((v) => f(v)));
  const n = new Mutex(3);
  console.log(n.with((v) => count(v)));
  const rw = new RwLock([4, 5, 6]);
  console.log(rw.write((...xs) => xs.length), rw.read((v) => count(...v)));
}

main();
