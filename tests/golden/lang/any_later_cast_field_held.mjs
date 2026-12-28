// Node twin of any_later_cast_field_held.velt: prints its .out.

function alone() {
  const o = { q: 1 };
  o.p = 3;
  return o.p;
}

function held() {
  const o = { q: 1 };
  o.p = 3;
  const big = { inner: o };
  const b = big;
  b.inner.p = 6;
  console.log(alone(), o.p);
}
held();
