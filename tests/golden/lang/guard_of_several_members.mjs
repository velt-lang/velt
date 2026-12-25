function sized(e) {
    return "size" in e;
}
function present(e) {
    return e !== null && "size" in e;
}
function must(e) {
    if (!("size" in e)) {
        throw new Error("no size");
    }
}
const list = [{ size: 5, n: 1 }, { to: "x" }, { size: 7 }];
for (const q of list) {
    if (sized(q)) {
        console.log(q.size);
    }
    else {
        console.log(q.to);
    }
    console.log(sized(q) && "n" in q ? q.n : "-");
    try {
        must(q);
        console.log(q.size);
    }
    catch (e) {
        console.log(e.message);
    }
}
const some = [...list, null];
console.log(some.map((q) => (present(q) ? q.size : q === null ? "null" : q.to)).join());
const held = { e: { size: 2, n: 3 } };
console.log(sized(held.e) ? held.e.size : held.e.to);
// A use that only one member allows: the guard is checked to have answered for that one.
function alone(x) {
    if (!sized(x)) {
        return x.to;
    }
    const { size } = { ...x };
    return size + " " + [x].map((f) => f.size).join();
}
function mapped(x) {
    return sized(x) ? [x].map((f) => f.size) : [];
}
console.log(alone(list[2]), alone(list[1]), mapped(list[2]), mapped(list[1]));
// A guard that a constant holds.
const isSized = (e) => "size" in e;
function which(o) {
    return isSized(o.e) ? "size " + o.e.size : o.e.to;
}
function double(e) {
    if (isSized(e)) {
        const f = e;
        return f.size * 2;
    }
    return 0;
}
for (const q of list) {
    console.log(isSized(q) ? q.size : q.to, which({ e: q }));
}
console.log(double(list[2]), double(list[1]));
