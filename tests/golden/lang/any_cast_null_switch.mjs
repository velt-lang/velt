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
