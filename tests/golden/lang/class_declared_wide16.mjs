// 16 declared fields: a wider order record (5-bit ranks, two words) keeps Node's key order.
// A sibling class with one declared field comes after: the record is the size the class
// with the most needs, for every class of the hierarchy.
class M0 {
  a = 1;
}
class M extends M0 {
}
class N extends M0 {
}
const m = new M();
console.log(Object.keys(m).join(','), 'd1' in m);
m.d16 = 0;
m.d1 = 1;
m.d8 = 2;
console.log(Object.keys(m).join(','));
console.log(JSON.stringify(m));
delete m.d1;
console.log(Object.keys(m).join(','), 'd1' in m);
m.d1 = 100;
m.d2 = 100;
console.log(Object.keys(m).join(','));
console.log(JSON.stringify(m));
const n = new N();
n.z = 1;
console.log(Object.keys(n).join(','), JSON.stringify(n));
