// The Node twin of tests/golden/lang/define_property_any_delete.velt (the same program without its
// types).
const a = { n: 1 };
const ha = a;
Object.defineProperty(a, "hid", { value: 9, configurable: true });
Object.defineProperty(a, "keep", { value: 4, configurable: true });
console.log(ha.hid, "hid" in ha);
console.log(delete ha.hid, ha.hid, "hid" in ha, ha.keep);
console.log(delete ha.hid, delete ha.missing);
// Defined again after the delete: a new property.
Object.defineProperty(a, "hid", { value: 10 });
console.log(ha.hid, "hid" in ha);

class Holder {
  x = 0;
}
const h = new Holder();
const hh = h;
Object.defineProperty(h, "fn", { value: () => 3, configurable: true });
console.log(hh.fn());
console.log(delete hh.fn, "fn" in hh);
