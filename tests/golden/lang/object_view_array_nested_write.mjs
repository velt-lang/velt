const p = {
    x: 1,
    y: "a",
    i: {
        n: 1,
        m: 2
    }
};
const one = p;
one.i.n = 5;
const arr = [
    {
        x: 1,
        y: "b",
        i: {
            n: 4,
            m: 2
        }
    }
];
const views = arr;
console.log(p.i.n, views[0].i.n);
views[0].i.n = 9;
console.log(arr[0].i.n, arr[0].i.m, arr[0].y, views[0].i.n);
