const r = {
    a: 1,
    "3": 2,
    "true": 7,
    "null": 8,
    "undefined": 9,
    "1.5": 10,
    "x,y": 11,
    "[object Object]": 12,
    "P": 13
};
class P {
    n = 0;
    toString() {
        this.n++;
        return "P";
    }
}
const p = new P();
const keys = [
    3,
    "a",
    true,
    null,
    undefined,
    1.5,
    [
        "x",
        "y"
    ],
    {},
    p,
    99,
    "zz",
    -0,
    1e21
];
for (const k of keys){
    console.log(r[k], k in r, Object.hasOwn(r, k), Object.prototype.hasOwnProperty.call(r, k));
}
console.log(p.n);
for (const k of keys){
    r[k] = 100;
}
console.log(r, p.n);
for (const k of keys){
    r[k] += 1;
}
console.log(r, p.n);
for (const k of keys){
    r[k]++;
}
console.log(r, p.n);
for (const k of keys){
    r[k] ??= 5;
    r[k] ||= 6;
    r[k] &&= 7;
}
console.log(r, p.n);
for (const k of keys){
    delete r[k];
}
console.log(r, p.n);
const n = 3;
const lit = {
    [n]: 1,
    [keys[2]]: 2,
    [keys[8]]: 3,
    b: 4
};
console.log(lit);
const { [n]: got } = lit;
console.log(got);
const nested = {
    "3": {
        "4": [
            "q"
        ]
    }
};
const four = 4;
nested[n][four].push("w");
console.log(nested[n]?.[four]?.length, nested[four]?.[n]);
const ro = lit;
console.log(ro[n]);
const u = {
    "3": "s"
};
console.log(u[n]);
u[n] = [
    1
];
console.log(u);
const byNum = {
    3: "three"
};
console.log(byNum[n], byNum[keys[1]]);
const ix = {
    "3": 33
};
console.log(ix[n]);
ix[n] = 34;
console.log(ix);
