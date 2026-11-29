// Node twin of any_call_glue_reach.velt: the same program with its types removed.
function check(x) {
  if (x < 0) throw new RangeError("neg " + x);
  return x;
}
const table = { check, show: () => "shown" };
function helper(x) {
  return table.check(x);
}

const f = (x) => String(helper(x));
class H1 {
  n = 1;
  toString() {
    return f(this.n);
  }
}

class Plain {
  show(n) {
    return "plain " + n;
  }
}
class ViaHelper {
  show(n) {
    return "helper " + helper(n);
  }
}
class H2 {
  n = 2;
  s;
  constructor(s) {
    this.s = s;
  }
  toString() {
    return this.s.show(this.n);
  }
}

class Base0 {
  label(n) {
    return "base " + n;
  }
  toString() {
    return this.label(2);
  }
}
class Sub0 extends Base0 {
           label(n) {
    return "sub " + helper(n);
  }
}

function fmt(n, g) {
  return "fmt " + g(n);
}
class H4 {
  n = 4;
  toString() {
    return fmt(this.n, (x) => helper(x));
  }
}

const g = (x) => helper(x) * 2;
class H5 {
  n = 5;
  toJSON() {
    return g(this.n);
  }
}

class H8 extends Error {
  get message() {
    return "message " + f(3);
  }
}

class H9 {
  toString() {
    const k = () => helper(2);
    return "k" + k();
  }
}

class G6 {
  xs = [3, 1, 2];
  toString() {
    return this.xs.toSorted((a, b) => helper(a) - helper(b)).join(",");
  }
}

console.log(String(new H1()));
console.log(`${new H2(new Plain())} ${new H2(new ViaHelper())}`);
console.log(String(new Base0()), String(new Sub0()));
console.log(String(new H4()));
console.log(JSON.stringify({ h: new H5() }));
console.log(new H8().message);
console.log(String(new H9()));
console.log(String(new G6()));
try {
  table.check(-1);
} catch (e) {
  console.log("caught", `${e}`);
}
