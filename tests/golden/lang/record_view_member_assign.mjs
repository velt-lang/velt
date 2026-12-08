// Node twin of tests/golden/lang/record_view_member_assign.velt.
class OnlyFn { cb = () => 1; }
class OnlySetter { seen = 0; set v(x) { this.seen = x; } }
const o = Object.seal(new OnlyFn());
Object.assign(o, { cb: () => 7 });
console.log(o.cb());
const s = Object.seal(new OnlySetter());
Object.assign(s, { v: 5 });
console.log(s.seen);
