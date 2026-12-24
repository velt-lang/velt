const p = {
    x: 1,
    y: "a",
    i: {
        n: 1,
        m: 2
    }
};
const one = p;
one.x++;
one.i.n++;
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
console.log(p.x, p.i.n, views[0].x, views[0].i.n);
const old = views[0].x++;
const nested = ++views[0].i.n;
console.log(old, nested, arr[0].x, arr[0].i.n, arr[0].y);
