function check(x) {
    if (x < 0) throw new RangeError("negative " + x);
    return x;
}
const table = {
    check
};
class Order {
    byTable(a, b) {
        return table.check(b) - table.check(a);
    }
    direct(a, b) {
        if (a < 0 || b < 0) throw new RangeError("direct");
        return a - b;
    }
}
function caught(name, f) {
    try {
        console.log(name, f().join());
    } catch (e) {
        console.log(name, e instanceof RangeError, e.message);
    }
}
const order = new Order();
const good = [
    3,
    1,
    2
];
const bad = [
    2,
    -1
];
caught("arrow", ()=>good.slice().sort((a, b)=>order.byTable(a, b)));
caught("arrow", ()=>bad.slice().sort((a, b)=>order.byTable(a, b)));
caught("method", ()=>good.slice().sort(order.byTable));
caught("method", ()=>bad.slice().sort(order.byTable));
caught("own error", ()=>good.slice().sort(order.direct));
caught("own error", ()=>bad.slice().sort(order.direct));
caught("toSorted", ()=>good.toSorted(order.byTable));
caught("toSorted", ()=>bad.toSorted(order.byTable));
const held = order.byTable;
caught("held", ()=>good.slice().sort((a, b)=>held(a, b)));
caught("held", ()=>bad.slice().sort((a, b)=>held(a, b)));
function logged(target) {
    return new Proxy(target, {
        get: (o, key)=>o[key]
    });
}
const seen = logged(new Order());
caught("proxy", ()=>good.slice().sort((a, b)=>seen.direct(a, b)));
caught("proxy", ()=>bad.slice().sort((a, b)=>seen.direct(a, b)));
