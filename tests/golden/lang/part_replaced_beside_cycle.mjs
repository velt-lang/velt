// check: no leaks
// The part that is replaced is held by one of two or three classes that hold each other, and each
// of them is given beside the object holding it: which is asked first makes no difference. Output
// checked against Node.
function heap(a        )         {
  return a + "-".repeat(40);
}

function junk()         {
  return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length + heap("yyyyyyyyyyyyyyyyyy").length;
}

class I2 {
  s         = heap("a");
}

function S   (q   )         {
  const s = `${q}`;
  junk();
  return s.length;
}

class H1 {
  c     = new I2();
  toString()         {
    this.c = new I2();
    junk();
    return "h";
  }
}

class A1 {
  bs       = [];
  h     = new H1();
}

class B1 {
  xs       = [];
}

class R1 {
  a     = new A1();
  b     = new B1();
}

function a1(w    , q    )         {
  const x = w.h.c;
  S(q.a.h);
  junk();
  return x.s.length;
}

function b1(w    , q    )         {
  const x = w.xs[0].h.c;
  S(q.b.xs[0].h);
  junk();
  return x.s.length;
}

function t1()       {
  const r = new R1();
  r.b.xs.push(new A1());
  console.log(a1(r.a, r));
  console.log(b1(r.b, r));
}

class H2 {
  c     = new I2();
  toString()         {
    this.c = new I2();
    junk();
    return "h";
  }
}

class A2 {
  bs       = [];
  h     = new H2();
}

class B2 {
  xs       = [];
}

class R2 {
  a     = new A2();
  b     = new B2();
}

function a2(w    , q    )         {
  const x = w.h.c;
  S(q.a.h);
  junk();
  return x.s.length;
}

function b2(w    , q    )         {
  const x = w.xs[0].h.c;
  S(q.b.xs[0].h);
  junk();
  return x.s.length;
}

function t2()       {
  const r = new R2();
  r.b.xs.push(new A2());
  console.log(b2(r.b, r));
  console.log(a2(r.a, r));
}

class H3 {
  c     = new I2();
  toString()         {
    this.c = new I2();
    junk();
    return "h";
  }
}

class A3 {
  bs       = [];
  h     = new H3();
}

class B3 {
  cs       = [];
}

class C3 {
  xs       = [];
}

class R3 {
  a     = new A3();
  b     = new B3();
  c     = new C3();
}

function a3(w    , q    )         {
  const x = w.h.c;
  S(q.a.h);
  junk();
  return x.s.length;
}

function b3(w    , q    )         {
  const x = w.cs[0].xs[0].h.c;
  S(q.b.cs[0].xs[0].h);
  junk();
  return x.s.length;
}

function c3(w    , q    )         {
  const x = w.xs[0].h.c;
  S(q.c.xs[0].h);
  junk();
  return x.s.length;
}

function t3()       {
  const r = new R3();
  r.c.xs.push(new A3());
  const c = new C3();
  c.xs.push(new A3());
  r.b.cs.push(c);
  console.log(a3(r.a, r));
  console.log(b3(r.b, r));
  console.log(c3(r.c, r));
}

t1();
t2();
t3();
