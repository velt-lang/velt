class Box {
    v = null;
    name = "box";
}
class Tagged extends Box {
    tags = [
        "t"
    ];
    other = null;
}
class Row {
    n;
    data = null;
    list = [];
    constructor(n){
        this.n = n;
    }
    id() {
        return this.n;
    }
}
class Wide extends Row {
    more = "m" + this.n;
}
function round(i) {
    const b = i % 2 === 0 ? new Box() : new Tagged();
    b.v = b;
    if (b instanceof Tagged) b.other = [
        b,
        "x" + i
    ];
    const r = i % 3 === 0 ? new Wide(i) : new Row(i);
    const it = r;
    r.data = it;
    r.list.push(b, r, {
        back: r
    });
    return it.id() + b.v.name.length;
}
function main() {
    const kept = new Tagged();
    kept.v = {
        me: kept
    };
    let n = 0;
    for(let i = 0; i < 12000; i++)n += round(i);
    console.log(n, kept.v.me === kept, kept.v.me.tags[0]);
}
main();
