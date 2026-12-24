function tag(v) {
    const x = v;
    switch(typeof x){
        case "object":
            return "object";
        case "undefined":
            return "undefined";
    }
    return "other";
}
function value(v) {
    const x = v;
    switch(x){
        case undefined:
            return "undefined";
        default:
            return "a value";
    }
}
function letter(v) {
    const x = v;
    switch(x){
        case "a":
            return "A";
        case "b":
            return "B";
        case undefined:
            return "none";
    }
}
for (const v of [
    null,
    undefined,
    {
        title: "tom"
    }
]){
    console.log(tag(v), value(v));
}
console.log(letter("a"), letter("b"), letter(undefined));
function kind(v) {
    const x = v;
    switch(typeof x){
        case "number":
            return "number " + (x + 1);
        case "object":
            return "object";
        default:
            return "default";
    }
}
function union(v) {
    const x = v;
    let out = typeof x === "object" ? "null: " : "";
    switch(typeof x){
        case "string":
            out += x.toUpperCase();
            break;
        case "object":
            out += "object, ";
        case "undefined":
            out += "nothing";
            break;
        case "number":
            out += x * 2;
    }
    return out;
}
for (const v of [
    null,
    undefined,
    5
]){
    console.log(kind(v), union(v));
}
console.log(union("ab"));
