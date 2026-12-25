function signal(target) {
    if (target === null || typeof target !== "object" && typeof target !== "function") {
        return "wrapped " + signal({
            value: target
        });
    }
    return typeof target;
}
console.log(signal(5), signal("a"), signal(true), signal(null), signal(undefined));
console.log(signal({
    a: 1
}), signal([
    1
]), signal(()=>1), signal(new Map()));
const either = [
    "s",
    {
        a: 1
    }
];
console.log(either.map((e)=>signal(e)).join());
const held = [
    1,
    {
        b: 2
    },
    null
];
console.log(held.map((h)=>signal(h)).join());
function depth(x, n) {
    if (!(typeof x === "object" && x !== null || typeof x === "function")) {
        return depth([
            x
        ], n + 1);
    } else {
        return n;
    }
}
console.log(depth("a", 0), depth({
    a: 1
}, 0), depth(null, 0));
function text(x) {
    if (typeof x === "string") {
        return "text " + text({
            x
        });
    }
    if (x === null) {
        return "null " + text([
            x
        ]);
    }
    return typeof x;
}
console.log(text("a"), text(1), text(null), text({
    a: 1
}));
function parse(x) {
    if (typeof x === "number" || typeof x === "string") {
        if (String(x) === "bad") {
            throw new Error("bad");
        }
        return parse({
            x
        });
    }
    return 1;
}
try {
    console.log(parse(1), parse({
        a: 1
    }), parse("bad"));
} catch (e) {
    console.log(e.message);
}
