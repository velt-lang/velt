function mk(name) {
    return {
        name,
        run () {
            return this.name.length;
        }
    };
}
class Named {
    name;
    constructor(name){
        this.name = name;
    }
    run() {
        return -this.name.length;
    }
}
const c = mk("c");
const d = mk("dd");
c.next = d;
c.tag = "t";
const l = c;
console.log(l.next?.name, l.next?.run(), l.next === d, l.tag);
d.name = "ddd";
console.log(c.next.run(), Object.keys(c).join());
l.next = new Named("kk");
console.log(l.next.run(), l.next instanceof Named, c.next?.name);
l.next = undefined;
console.log(l.next, "next" in c, c.run());
delete l.next;
console.log("next" in c, l.tag);
const root = mk("root");
const mid = mk("mid");
const leaf = mk("leaf");
root.parent = null;
mid.parent = root;
leaf.parent = mid;
root.provides = new Map([
    [
        "x",
        1
    ]
]);
function find(from, key) {
    let at = from;
    while(at != null){
        const v = at.provides?.get(key);
        if (v !== undefined) {
            return v;
        }
        at = at.parent;
    }
    return undefined;
}
console.log(find(leaf, "x"), find(leaf, "y"), root.parent);
const rows = [
    {
        id: 1
    },
    {
        id: 2
    }
];
rows[0].owners = [
    mk("a"),
    new Named("bb")
];
rows[0].by = mk("ccc");
rows[1].by = "text";
for (const r of rows){
    const e = r;
    const by = e.by;
    console.log(r.id, e.owners?.map((o)=>o.run()).join(), typeof by === "string" ? by : by?.run());
}
