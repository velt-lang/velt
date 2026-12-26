// Node twin of class_spread_plain.velt.
class Base {
    y = 2;
    s = 1;
    read() {
        return this.s;
    }
}
class Sub extends Base {
    last = true;
}
const p = new Base();
let c = {
    ...p
};
c = {
    y: 3
};
const rows = [
    {
        ...p
    }
];
rows.push({
    y: 4
});
function pick(a, b, first) {
    return first ? a : b;
}
const e = {
    ...p,
    y: 1
};
const same = {
    y: 5
};
console.log(c.y, rows.length, pick({
    ...p
}, {
    y: 7
}, false).y, same.y);
const bump = (o)=>{
    o.y++;
    return o.y;
};
for (const from of [
    p,
    new Sub()
]){
    const copy = {
        ...from
    };
    console.log(bump({
        ...from
    }), bump(copy), copy.y, from.y);
    const dto = copy;
    dto.y = 9;
    console.log(copy.y);
    const { y, ...rest } = from;
    let kept = rest;
    kept = {};
    console.log(y, kept === rest);
}
