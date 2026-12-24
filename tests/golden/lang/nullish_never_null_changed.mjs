// Node twin of nullish_never_null_changed.velt.
const long = "a text that is long enough for the heap ";
class Bag {
    items = [
        long + 1,
        long + 2
    ];
    each() {
        (this.items ?? []).forEach((x)=>{
            this.items = [
                x
            ];
        });
        return this.items.length;
    }
    grow() {
        const out = (this.items ?? []).map((x, i)=>{
            if (this.items.length < 4) {
                this.items.push(x + i);
            }
            return x.slice(-3);
        });
        return out.join() + " " + this.items.length;
    }
}
function replaced() {
    let u = [
        long + 3
    ];
    const t = (u ?? []).map((x)=>{
        u = [
            x,
            x
        ];
        return x;
    });
    return t.join("") + " " + u.length;
}
function emptied(p) {
    let t = "";
    (p ?? []).forEach((x)=>{
        p.length = 0;
        p.push(long + "new");
        t += x.slice(-3);
    });
    return t + " " + p.length;
}
function each(xs, f) {
    let t = "";
    for(let i = 0; i < xs.length; i++){
        const x = xs[i];
        f(x);
        t += x.slice(-3);
    }
    return t;
}
function given() {
    const o = {
        v: [
            long + 4,
            long + 5
        ]
    };
    const t = each(o.v ?? [], ()=>{
        o.v = [];
    });
    return t + " " + o.v.length;
}
console.log(new Bag().each());
console.log(new Bag().grow());
console.log(replaced());
console.log(emptied([
    long + 6,
    long + 7
]));
console.log(given());
