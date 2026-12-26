// Node twin of any_frozen_array_write.velt: prints any_frozen_array_write.out.
const ro = Object.freeze({
    a: 1,
    list: Object.freeze([
        3,
        1,
        2
    ])
});
try {
    console.log(ro.list.push(2));
    console.log("push", "went on");
} catch (e) {
    console.log("push", e instanceof TypeError, e.message);
}
try {
    console.log(ro.list.push());
    console.log("push none", "went on");
} catch (e) {
    console.log("push none", e instanceof TypeError, e.message);
}
try {
    console.log(ro.list.pop());
    console.log("pop", "went on");
} catch (e) {
    console.log("pop", e instanceof TypeError, e.message);
}
try {
    console.log(ro.list.shift());
    console.log("shift", "went on");
} catch (e) {
    console.log("shift", e instanceof TypeError, e.message);
}
try {
    console.log(ro.list.unshift(1, 2));
    console.log("unshift", "went on");
} catch (e) {
    console.log("unshift", e instanceof TypeError, e.message);
}
try {
    console.log(ro.list.splice(0, 1));
    console.log("splice", "went on");
} catch (e) {
    console.log("splice", e instanceof TypeError, e.message);
}
try {
    console.log(ro.list.splice(1));
    console.log("splice all", "went on");
} catch (e) {
    console.log("splice all", e instanceof TypeError, e.message);
}
try {
    console.log(ro.list.splice(1, 0, 9));
    console.log("splice in", "went on");
} catch (e) {
    console.log("splice in", e instanceof TypeError, e.message);
}
try {
    console.log(ro.list.splice(3, 0));
    console.log("splice same", "went on");
} catch (e) {
    console.log("splice same", e instanceof TypeError, e.message);
}
try {
    console.log(ro.list.sort());
    console.log("sort", "went on");
} catch (e) {
    console.log("sort", e instanceof TypeError, e.message);
}
try {
    console.log(ro.list.sort((x, y)=>x - y));
    console.log("sort by", "went on");
} catch (e) {
    console.log("sort by", e instanceof TypeError, e.message);
}
try {
    console.log(ro.list.reverse());
    console.log("reverse", "went on");
} catch (e) {
    console.log("reverse", e instanceof TypeError, e.message);
}
try {
    console.log(ro.list.fill(0, 1));
    console.log("fill", "went on");
} catch (e) {
    console.log("fill", e instanceof TypeError, e.message);
}
try {
    console.log(ro.list.fill(0, 3) === ro.list);
    console.log("fill none", "went on");
} catch (e) {
    console.log("fill none", e instanceof TypeError, e.message);
}
try {
    console.log(ro.list.fill(0, 1, 1) === ro.list);
    console.log("fill end", "went on");
} catch (e) {
    console.log("fill end", e instanceof TypeError, e.message);
}
try {
    console.log(ro.list.copyWithin(0, 1));
    console.log("copyWithin", "went on");
} catch (e) {
    console.log("copyWithin", e instanceof TypeError, e.message);
}
try {
    ro.list[0] = 1;
    console.log("set", "went on");
} catch (e) {
    console.log("set", e instanceof TypeError, e.message);
}
try {
    ro.list["1"] = 1;
    console.log("set text", "went on");
} catch (e) {
    console.log("set text", e instanceof TypeError, e.message);
}
try {
    ro.list[3] = 1;
    console.log("set end", "went on");
} catch (e) {
    console.log("set end", e instanceof TypeError, e.message);
}
try {
    ro.list.length = 0;
    console.log("length", "went on");
} catch (e) {
    console.log("length", e instanceof TypeError, e.message);
}
try {
    console.log(Reflect.set(ro.list, 0, 5));
    console.log("Reflect.set", "went on");
} catch (e) {
    console.log("Reflect.set", e instanceof TypeError, e.message);
}
try {
    console.log(Reflect.set(ro, "a", 5));
    console.log("Reflect.set field", "went on");
} catch (e) {
    console.log("Reflect.set field", e instanceof TypeError, e.message);
}
try {
    console.log(ro.list.map((x)=>x + 1).join());
    console.log("map", "went on");
} catch (e) {
    console.log("map", e instanceof TypeError, e.message);
}
try {
    const c = ro.list.slice();
    c.push(4);
    console.log(c.join());
    console.log("slice", "went on");
} catch (e) {
    console.log("slice", e instanceof TypeError, e.message);
}
console.log(ro.list.join(), ro.a);
const xs = [
    1,
    2
];
const held = xs;
held.push(3);
Object.freeze(xs);
try {
    console.log(xs.push(4));
    console.log("typed", "went on");
} catch (e) {
    console.log("typed", e instanceof TypeError, e.message);
}
try {
    console.log(held.push(4));
    console.log("held", "went on");
} catch (e) {
    console.log("held", e instanceof TypeError, e.message);
}
try {
    held.length = 1;
    console.log("held short", "went on");
} catch (e) {
    console.log("held short", e instanceof TypeError, e.message);
}
const one = Object.freeze([
    "x"
]);
try {
    console.log(one.sort() === one && one.reverse() === one);
    console.log("one", "went on");
} catch (e) {
    console.log("one", e instanceof TypeError, e.message);
}
try {
    console.log(one.push("y"));
    console.log("one push", "went on");
} catch (e) {
    console.log("one push", e instanceof TypeError, e.message);
}
const free = [
    "a"
];
try {
    console.log(free.push("b"));
    console.log("free", "went on");
} catch (e) {
    console.log("free", e instanceof TypeError, e.message);
}
console.log(xs, held === xs, free);
