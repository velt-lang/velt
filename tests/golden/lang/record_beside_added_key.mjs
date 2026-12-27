// Node twin of record_beside_added_key.velt.
const src = {
    a: 1,
    b: "x"
};
const v = src;
const n = v;
const rec = JSON.parse('{"a":1}');
n.a = 7;
const back = n;
back.c = 3;
console.log(n.a, back.c, JSON.stringify(back), JSON.stringify(rec));
