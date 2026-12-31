const one = {
    n: 1,
    d: null
};
const item = one;
one.n = 6;
console.log(item.n);
item.d = new Date(5);
console.log(one.d.getTime());
item.onClick = ()=>item.n * 2;
console.log(one.onClick());
one.onClick = ()=>42;
console.log(item.onClick());
one.m = new Map([
    [
        "a",
        1
    ]
]);
item.m.set("b", 2);
console.log(one.m.size);
function up(i) {
    i.n++;
}
up(one);
up(one);
console.log(one.n, item.n);
const items = [
    {
        n: 1,
        d: null
    },
    {
        n: 2,
        d: new Date(1),
        onClick: ()=>3
    }
];
const its = items;
its[1].n = 9;
items[0].n = 8;
console.log(items[1].n, its[0].n, its[1].onClick());
class C {
    n = 1;
    d = null;
    go() {
        return this.n;
    }
}
const c = new C();
const ca = c;
const ci = ca;
ci.n = 5;
console.log(c.go(), c.n);
const net = {
    n: 1,
    next: {
        n: 2,
        next: null
    }
};
const nn = net;
nn.next.n = 20;
console.log(net.next.n);
