// Node twin of tests/golden/lang/record_view_spread_new_key.velt: the object sealed.
const none = Object.seal({});
const spread = none;
console.log(Object.keys(spread).length);
Object.assign(spread, { s: 1, t: 2 });
console.log("not reached");
