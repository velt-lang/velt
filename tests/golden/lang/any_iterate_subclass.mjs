class Numbers extends Set {
}
class Counts extends Map {
}
class Named extends Set {
    label = "n";
}
class Words extends Named {
}
function walk(u) {
    if (u instanceof Set) {
        for (const v of u){
            console.log(v);
        }
    }
}
const numbers = new Numbers([
    1,
    2
]);
for (const v of numbers){
    console.log(v);
}
const counts = new Counts([
    [
        "a",
        1
    ],
    [
        "b",
        2
    ]
]);
for (const [k, v] of counts){
    console.log(k, v);
}
walk(new Words([
    "x",
    "y"
]));
walk(new Named([
    4
]));
