// The Node twin of tests/golden/lang/define_property_any_added.velt (the same program without
// its types).
function defineFactory(setup) {
  const create = () => {
    const result = setup();
    const userDispose =
      typeof result.dispose === "function" ? result.dispose.bind(result) : null;
    let disposed = false;
    const dispose = () => {
      if (disposed) return;
      disposed = true;
      console.log("factory dispose");
      userDispose?.();
    };
    Object.defineProperty(result, "dispose", {
      value: dispose,
      enumerable: false,
      configurable: true,
      writable: true,
    });
    return result;
  };
  return create;
}

function isDisposable(value) {
  const dispose = value?.dispose;
  return typeof dispose === "function";
}

class Counter {
  n = 0;
  inc() {
    this.n++;
  }
}

const make = defineFactory(() => new Counter());
const c = make();
c.inc();
console.log(c.n, typeof c.dispose, "dispose" in c, isDisposable(c));
c.dispose();
c.dispose();
const other = new Counter();
console.log("dispose" in other, isDisposable(other));

const make2 = defineFactory(() => ({ x: 1, dispose() { console.log("user dispose"); } }));
const d = make2();
d.dispose();

const make3 = defineFactory(() => ({ y: 2 }));
const e = make3();
console.log(e.y, isDisposable(e));
e.dispose();

const box = { tag: "box" };
Object.defineProperty(box, "hidden", { value: 42 });
console.log(box.hidden, "hidden" in box, Object.keys(box));
