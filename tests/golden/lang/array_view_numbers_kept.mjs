// A loop over arrays that are views asks a trap at each element: the sum, the count and what the callers
// hold are as they were after it.
function dot(a, b) {
    let sum = 0.0;
    for(let i = 0; i < a.length; i += 1){
        sum += a[i] * b[i];
    }
    return sum;
}
const plain = [
    1,
    2,
    3,
    4
];
let asked = 0;
const counts = new Proxy([
    1,
    2,
    3,
    4
], {
    get (t, k) {
        asked += 1;
        const [a, b, c, d] = [
            asked * 1.5,
            asked * 2.5,
            asked * 3.5,
            asked * 4.5
        ];
        return a + b + c + d > 0 ? Reflect.get(t, k) : 0;
    }
});
function tried(a, x, y, z) {
    const [p, q, r] = [
        x * 1.5,
        y * 2.5,
        z * 3.5
    ];
    let got = "";
    let all = 0;
    for(let i = 0; i < 3; i += 1){
        got = `${dot(plain, a)} ${dot(a, plain)} ${dot(plain, plain)}`;
        all += p + q + r;
    }
    return `${got} ${p} ${q} ${r} ${all}`;
}
console.log(tried(counts, 1, 2, 3));
console.log(tried([
    2,
    2,
    2,
    2
], 1, 2, 3));
console.log(tried(new Proxy([
    1,
    1,
    1,
    1
], {}), 4, 5, 6));
console.log(asked > 0);
