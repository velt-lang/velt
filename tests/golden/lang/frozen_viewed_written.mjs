// A write through a typed view of a frozen object (an interface of fields, the same storage) is
// tested against its frozen mark too: Node's `TypeError`, uncaught here (#2623).
const made = new Proxy({}, {});

const s = Object.freeze({ n: 1 });
s.n = 2;
console.log(s.n);
