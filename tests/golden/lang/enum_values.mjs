var Color = /*#__PURE__*/ function(Color) {
    Color["Red"] = "red";
    Color["Green"] = "green";
    return Color;
}(Color || {});
console.log(Object.values(Color), Object.keys(Color));
var Hue = /*#__PURE__*/ function(Hue) {
    Hue["Red"] = "red";
    Hue["Green"] = "green";
    return Hue;
}(Hue || {});
const names = [
    "red",
    "green"
];
console.log(names.join());
function parse(s) {
    return Object.values(Hue).find((c)=>c === s);
}
function isHue(s) {
    return Object.values(Hue).includes(s);
}
console.log(parse("green"), parse("x"), isHue("red"), [
    "red",
    "blue"
].filter(isHue));
const k = "Red";
console.log(Hue[k], "green");
var N = /*#__PURE__*/ function(N) {
    N[N["A"] = 0] = "A";
    N[N["B"] = 5] = "B";
    N[N["C"] = 6] = "C";
    return N;
}(N || {});
console.log(Object.keys(N), Object.values(N), Object.entries(N).length, N);
for(const k in N){
    console.log(k);
}
const n = 5;
let i = 5;
console.log(N[i], n + 1, "A" in N);
console.log(Object.values(N).filter((v)=>typeof v === "number"));
console.log(N[0], N[5], N[6]);
var Perm = /*#__PURE__*/ function(Perm) {
    Perm[Perm["None"] = 0] = "None";
    Perm[Perm["Read"] = 1] = "Read";
    Perm[Perm["Write"] = 2] = "Write";
    Perm[Perm["Exec"] = 4] = "Exec";
    Perm[Perm["RW"] = 3] = "RW";
    Perm[Perm["All"] = 7] = "All";
    return Perm;
}(Perm || {});
console.log(3, 7, Perm[3], Perm[4], Object.keys(Perm).length, Perm);
var Lv = /*#__PURE__*/ function(Lv) {
    Lv[Lv["Low"] = 1] = "Low";
    Lv[Lv["High"] = 8] = "High";
    return Lv;
}(Lv || {});
console.log(8, 1);
var Neg = /*#__PURE__*/ function(Neg) {
    Neg[Neg["A"] = -1] = "A";
    Neg[Neg["B"] = 0] = "B";
    return Neg;
}(Neg || {});
