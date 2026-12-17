// The Node twin of tests/golden/lang/define_property_any_redefine.velt (the same program without
// its types).
class Box {
  n = 1;
}

// The same descriptor again (`configurable` is `false` when left out), and one that names the
// attributes as they are.
const a= { tag: "a" };
Object.defineProperty(a, "id", { value: 1 });
Object.defineProperty(a, "id", { value: 1 });
Object.defineProperty(a, "id", { value: 1, writable: false, enumerable: false, configurable: false });
console.log(a.id);

// Writable, not configurable: another value, a write, then read-only with the same value.
const b= { tag: "b" };
Object.defineProperty(b, "w", { value: 1, writable: true });
Object.defineProperty(b, "w", { value: 2 });
console.log(b.w);
b.w = 3;
console.log(b.w);
Object.defineProperty(b, "w", { value: 4, writable: false });
Object.defineProperty(b, "w", { value: 4 });
console.log(b.w);

// Configurable: a descriptor without `writable` keeps it.
const c= { tag: "c" };
Object.defineProperty(c, "k", { value: "x", writable: true, configurable: true });
Object.defineProperty(c, "k", { value: "y" });
console.log(c.k);
c.k = "z";
console.log(c.k);

// The same object as the value again, on a class instance held as `object`.
const box = new Box();
const shared = { n: 5 };
Object.defineProperty(box, "ref", { value: shared });
Object.defineProperty(box, "ref", { value: shared });
console.log((box).ref.n);

// A write through `any` to a writable property of a class instance, and to its own field.
Object.defineProperty(box, "rw", { value: 1, writable: true });
const held = box;
held.rw = 7;
held.n = 2;
console.log(held.rw, box.n, held.n);
