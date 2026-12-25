const K = "k";
const SYM = Symbol("s");
const obj = {
    x: 1
};
var Color = /*#__PURE__*/ function(Color) {
    Color["Red"] = "red";
    Color["Blue"] = "blue";
    return Color;
}(Color || {});
function which(v) {
    switch(v){
        case K:
            return "K";
        case SYM:
            return "SYM";
        case obj:
            return "obj";
        case undefined:
            return "undefined";
        case null:
            return "null";
        case -1:
            return "-1";
        case NaN:
            return "never";
        case true:
            return "true";
        case "blue":
            return "blue";
        case "x":
        case "y":
            return "x or y";
    }
    return "-";
}
const values = [
    "k",
    SYM,
    obj,
    {
        x: 1
    },
    undefined,
    null,
    -1,
    NaN,
    true,
    false,
    "blue",
    "x",
    "y",
    0,
    "-1"
];
console.log(values.map((v)=>which(v)).join(" "));
function span(v) {
    switch(v){
        case "span":
            return 1;
        case 1:
            return 2;
        case null:
            return 3;
    }
    return 0;
}
console.log(span("span"), span(1), span(null), span(undefined), span("1"));
let count = 0;
function next() {
    count++;
    return count;
}
switch(next()){
    case 2:
        console.log("two");
    case 1:
        console.log("one");
    case 3:
        console.log("three");
        break;
    case 4:
        console.log("four");
}
console.log(count);
function falls(v) {
    switch(v.kind){
        case "x":
            console.log("x");
        default:
            console.log("default");
        case "y":
            console.log("y");
    }
}
falls({
    kind: "x"
});
falls({
    kind: "z"
});
falls({
    kind: "y"
});
falls({});
for (const v of [
    1,
    2,
    3
]){
    switch(v){
        case 2:
            continue;
        default:
            console.log("v", v);
    }
}
const a = "a";
const two = 2;
const word = [
    "a",
    "b"
][0];
switch(word){
    case two:
        console.log("two");
        break;
    case a:
        console.log("a");
        break;
}
switch(count + 1){
    case a:
        console.log("a");
        break;
    case two:
        console.log("two");
        break;
}
