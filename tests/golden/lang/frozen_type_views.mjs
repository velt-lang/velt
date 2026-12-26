// Node twin of frozen_type_views.velt: prints its .out.

const frozen = Object.freeze({
    tag: "f",
    n: 1
});
const own = {
    tag: "a",
    n: 1
};
const seen = own;
seen.tag = "b";
console.log(own);
delete seen.tag;
console.log(own, "tag" in own, frozen.n);
const late = {
    tag: "l",
    n: 2
};
const before = late;
Object.freeze(late);
try {
    before.tag = "x";
    console.log("written");
} catch (e) {
    console.log(e.message);
}
try {
    delete before.tag;
    console.log("deleted");
} catch (e) {
    console.log(e.message);
}
console.log(late, Object.isFrozen(before), Object.isFrozen(late), Object.isFrozen(own));
const line = {
    a: {
        x: 1,
        y: 2
    },
    b: {
        x: 3,
        y: 4
    },
    name: "l"
};
Object.freeze(line.a);
const ends = line;
try {
    ends.a.x = 9;
    console.log("written");
} catch (e) {
    console.log(e.message);
}
ends.b.x = 9;
console.log(JSON.stringify(line));
const points = [
    {
        x: 1,
        y: 1
    },
    {
        x: 2,
        y: 2
    }
];
Object.freeze(points[1]);
for (const p of points){
    try {
        p.x += 10;
    } catch (e) {
        console.log(e.message);
    }
}
console.log(JSON.stringify(points));
const whole = {
    x: 5,
    y: 6
};
Object.freeze(whole);
try {
    whole.y = 7;
    console.log("written");
} catch (e) {
    console.log(e.message);
}
console.log(whole);
