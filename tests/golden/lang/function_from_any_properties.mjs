const stamped = Object.assign(() => 1, { stamp: "x" });
const f = stamped;
const back = f;
console.log(back.stamp, back === stamped, Object.keys(back).join(), typeof f, f(), back());
back.stamp = "y";
console.log(stamped.stamp, f.stamp);
const twice = f;
console.log(twice.stamp, twice());
const seen = new Map([[stamped, "found"]]);
console.log(seen.get(f), seen.get(twice), seen.get(() => 1));
function run(g) {
    const a = g;
    return String(a.stamp) + " " + String(g());
}
console.log(run(f), run(() => 2), [stamped, f, () => 3].map((h) => String(h.stamp)).join());
