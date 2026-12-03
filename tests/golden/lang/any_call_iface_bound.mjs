// Node twin of any_call_iface_bound.velt: the same program with its types removed.
const o = { f: (x) => x + 1 };

class S {
  get() {
    return o.f(1);
  }
}

const s = new S();
console.log(s.get());
