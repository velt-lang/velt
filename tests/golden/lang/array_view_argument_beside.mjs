// A large value lent out of an array beside another array that the function pushes onto, or that is a view
// whose trap changes what the value lies in.
function grown(xs, big) {
    for(let i = 0; i < 100; i += 1){
        xs.push(1.5);
    }
    return big[0] + big[5];
}
function read(xs, big) {
    return xs[0] + big[0] + big[5];
}
let bigs = [
    [
        1,
        2,
        3,
        4,
        5,
        6
    ]
];
const own = [];
console.log(grown(own, bigs[0]), own.length);
const trapped = new Proxy([
    4,
    5
], {
    get (t, k) {
        for(let i = 0; i < 100; i += 1){
            bigs.push([
                7,
                7,
                7,
                7,
                7,
                7
            ]);
        }
        bigs = [];
        return Reflect.get(t, k);
    }
});
console.log(read(trapped, bigs[0]), bigs.length);
