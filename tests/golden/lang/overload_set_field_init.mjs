// An overload set made in the initializer of a static or an instance field, and at module level: the
// function it calls is owned by every signature of it.
function cl(p) { return (x) => p + x; }
class K { static s = cl("abc"); static r = K.s; static one = K.s; static u = (K.s); }
class I { s = cl("inst"); t = (cl("two")); n = cl("opt"); q = cl("implicit"); }
function main() {
  const one = K.s;
  console.log(one(1));
  K.s = cl("def");
  const two = K.s;
  console.log(two(2), one("z"), K.r("r"), K.r(4), K.one(7), K.u("u"));
  const i = new I(); const j = new I();
  console.log(i.s(1), j.s("q"), i.t("t"), i.q(3), i.n ? i.n("n") : "none");
  i.s = j.t;
  console.log(i.s(5), j.t(6));
}
main();
const top = cl("top");
const top2 = top;
console.log(top(1), top2("b"));
