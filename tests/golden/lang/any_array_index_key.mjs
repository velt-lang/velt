// The Node twin of tests/golden/lang/any_array_index_key.velt (the same program without its
// types).
class Pt {
  x;
  constructor(x) {
    this.x = x;
  }
}

const xs= [10, "two", { k: 3 }, [4], null];
const keys = ["0", "1", "2", "3", "4", "5", "01", "00", "1.0", "-0", "+1", " 1", "1 ", "1e0"];
for (const key of keys.concat(["4294967294", "4294967295", "99999999999", "18446744073709551616", "18446744073709551617", "length"])) {
  const v = xs[key];
  console.log(JSON.stringify(key), typeof v, v === undefined ? "undefined" : JSON.stringify(v));
}
const ys= [1.5, 2.5];
const k = "1";
const ak= "0";
console.log(ys[k] + 1, ys[ak] * 2, ys["2"]);
const nested= { a: [[1, 2], [3]] };
console.log(nested.a["1"]["0"], nested["a"]["0"].length);
const pts= [new Pt(1), new Pt(2)];
console.log(pts["1"].x, pts["1"] instanceof Pt, pts["2"]);
const empty= [];
console.log(empty["0"]);
const t= ["x", 2];
console.log(t["0"], t["1"], t["2"]);
