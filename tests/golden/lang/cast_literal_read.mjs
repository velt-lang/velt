class Named {
    kind;
    constructor(kind){
        this.kind = kind;
    }
}
const isCircle = (x)=>x.kind === "circle";
const isTagged = (x)=>x.kind === "circle";
const isAnyCircle = (x)=>x.kind === "circle";
const isUnknownCircle = (x)=>"circle" === x.kind;
const notCircle = (x)=>x.kind !== "circle";
const isV2 = (m)=>m.version === 2;
const loose = (m)=>m.version == 2;
const isOn = (x)=>x.on ? "on" : "off";
const isAnyOn = (x)=>x.on === true;
const either = (x)=>x.kind === "square";
const maybe = (x)=>x.kind === "circle";
const chained = (x)=>x?.kind === "circle";
const anyChained = (x)=>x?.kind === "circle";
const deep = (x)=>x.shape.kind === "circle";
const twice = (x)=>x.kind === "circle";
const named = (x)=>x.kind === "circle";
const known = (c)=>c.kind === "circle";
const has = (x)=>x.kind !== undefined;
const kindOf = (x)=>typeof x.kind;
const given = (x)=>x.kind;
const bracket = (x)=>x["kind"] === "circle";
const first = (l)=>l[0] === "circle";
const satisfying = (x)=>x.kind === "circle";
const both = (x)=>x.kind === "circle" || x.kind === "square";
function area(x) {
    switch(x.kind){
        case "circle":
            return "circle";
        default:
            return "other";
    }
}
function side(x) {
    switch(x.kind){
        case "square":
            return x.side;
        default:
            return 0;
    }
}
function circles(xs, ys) {
    let n = 0;
    for(let i = 0; i < xs.length; i++){
        if (xs[i].kind === "circle") {
            n++;
        }
        switch(ys[i]["kind"]){
            case "circle":
                n += 10;
                break;
        }
    }
    return n;
}
function checked(x) {
    try {
        const k = x.kind;
        return k;
    } catch (e) {
        return "not a circle";
    }
}
const circle = {
    kind: "circle",
    r: 1
};
const square = {
    kind: "square",
    side: 2
};
const plain = {
    r: 3
};
console.log(isCircle(circle), isCircle(square), isCircle(plain));
console.log(isAnyCircle(circle), isAnyCircle(square), isAnyCircle(plain), isAnyCircle({
    kind: 1
}));
console.log(isUnknownCircle(circle), isUnknownCircle(plain), notCircle(circle), notCircle(plain));
const three = {
    version: 3
};
const two = {
    version: 2
};
const v2 = {
    version: 2,
    items: {
        a: 1
    }
};
console.log(isV2(v2), isV2({}), isV2(three), isV2(two));
console.log(loose(v2), loose({}), loose({
    version: "2"
}));
console.log(isOn({
    on: true,
    r: 1
}), isOn(plain), isAnyOn({
    on: true
}), isAnyOn({
    on: 1
}), isAnyOn(plain));
console.log(either(square), either(circle), either(plain), maybe({
    kind: "circle",
    r: 1
}), maybe(plain));
console.log(chained(circle), chained(plain), chained(undefined), anyChained(circle), anyChained(null), anyChained(square));
console.log(deep({
    shape: circle
}), deep({
    shape: square
}), deep({
    shape: {}
}));
console.log(twice(plain));
console.log(named(new Named("circle")), named(new Named("x")), known(circle));
console.log(has(circle), has(plain), kindOf(circle), kindOf(plain), given(circle), given(plain));
console.log(both(circle), both(square), both(plain));
console.log(area(circle), area(square), area(plain));
console.log(checked(circle), isTagged(circle), isTagged(square), side(circle), side(square));
console.log(bracket(circle), bracket(plain), first([
    "circle",
    1
]), first([
    "q",
    1
]), first([]));
console.log(satisfying(circle), satisfying(square), circles([
    circle,
    square
], [
    plain,
    circle
]));
