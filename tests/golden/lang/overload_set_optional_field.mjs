// An optional field holding an overloaded function is called once a check narrowed it.
const big = (x) => x;
const o = { s: big };
if (o.t) console.log(o.t('t'));
o.t = big;
if (o.t) console.log(o.t('t'));
const t = o.t; if (t) console.log(t('x'));
console.log(o.t?.('q'));
