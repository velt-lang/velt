function tagged(x) {
  if (x === 2) {
    throw new RangeError("tagged " + x);
  }
  return x + (this == null ? 1 : 2);
}
const t = tagged;
console.log(t(1));
try { t(2); } catch (e) { console.log("plain", `${e}`); }
const o = { m: t, 0: t };
console.log(o.m(1));
try { o.m(2); } catch (e) { console.log("method", `${e}`); }
const k = "m";
console.log(o[k](1));
try { o[k](2); } catch (e) { console.log("computed", `${e}`); }
try { o.m?.(2); } catch (e) { console.log("optional", `${e}`); }
try { t.call(null, 2); } catch (e) { console.log("call", `${e}`); }
try { t.bind(null)(2); } catch (e) { console.log("bind", `${e}`); }
const arr = [t];
try { arr[0](2); } catch (e) { console.log("element", `${e}`); }
const tt = (x) => { if (x === 2) throw new RangeError("tt"); return x; };
const p = new Proxy(tt, { apply(t, th, a) { return t(a[0]); } });
console.log(p(1));
try { p(2); } catch (e) { console.log("proxy", `${e}`); }
const po = { p };
try { po.p(2); } catch (e) { console.log("proxy member", `${e}`); }
const pp = new Proxy(tt, {});
try { pp(2); } catch (e) { console.log("proxy plain", `${e}`); }
