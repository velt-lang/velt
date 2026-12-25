// A getter in an object written through `any` to a record of integers runs when its value is read,
// not at the write, and once per read, as in Node (#5849).
class O {
  r = {};
  l = [];
}
const o = new O();
const a = o;
let gets = 0;
const src = {
  get p() {
    gets++;
    return 2;
  },
  q: 3,
};
a.r = src;
console.log(gets);
console.log(o.r["p"], gets, o.r["q"], gets);
a.l = [src];
console.log(gets);
console.log(o.l[0]["p"], gets);
