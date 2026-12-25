const keys = [];
const xs = [
    "a"
];
const p = new Proxy(xs, {
    set (t, k, v) {
        keys.push(String(k));
        t[k] = v;
        return true;
    }
});
p[0] = "A";
p.push("b");
p[1] = "B";
console.log(xs.join(), p.length, keys.splice(0).join());
p.push("c", "d");
console.log(xs.join(), keys.splice(0).join());
p.pop();
p.reverse();
console.log(xs.join(), keys.splice(0).join());
p.sort();
p.splice(1, 1);
console.log(xs.join(), p.length);
p.length = 1;
console.log(xs, keys.length);
