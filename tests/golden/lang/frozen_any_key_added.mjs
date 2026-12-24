const made = Object.freeze({
    n: 1
});
const point = {
    x: 2
};
Object.freeze(point);
for (const o of [
    made,
    point
]){
    try {
        o.extra = 4;
        console.log("added");
    } catch (e) {
        console.log(e instanceof TypeError, e.message);
    }
}
console.log(made, point);
