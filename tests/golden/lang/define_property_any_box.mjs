// The Node twin of tests/golden/lang/define_property_any_box.velt (the same program without its
// types).
const box = { tag: "box" };
Object.defineProperty(box, "hidden", { value: 42 });
console.log(box.hidden, "hidden" in box, Object.keys(box));
