class A {
    n = 1;
    go() {}
}
class T {
    n = 2;
    go() {}
    toString() {
        return "T!";
    }
}
class V {
    n = 3;
    go() {}
    valueOf() {
        return 33;
    }
    toString() {
        return "V!";
    }
}
const gs = [
    new A(),
    new T(),
    new V()
];
console.log(gs.join("|"));
console.log(`${gs}`);
console.log(String(gs[1]), `${gs[0]}`, "" + gs[2], gs[1] + "x");
console.log(gs.toString(), "" + gs);
const tp = [
    new T(),
    1
];
console.log(tp.join("/"), `${tp}`);
const on = [
    null,
    new T()
];
console.log(on.join("-"));
const u = gs[1];
console.log("" + u);
function jn(xs) {
    return xs.join("+") + " " + `${xs}`;
}
console.log(jn(gs));
console.log(jn(on));
class W {
    g;
    constructor(g){
        this.g = g;
    }
}
console.log([
    new W(gs[0])
].join(), [
    {
        g: gs[1]
    }
].join(), "" + new W(gs[0]));
let acc = "";
for (const g of gs){
    acc += g;
}
console.log(acc);
const mg = new Map([
    [
        "a",
        gs[2]
    ]
]);
console.log("" + mg.get("a"), "" + mg.get("b"));
