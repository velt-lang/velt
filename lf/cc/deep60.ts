const shared = <T>(x: T): T => x;
class S { n = 0; }
function d0(s: S): void { d1(s); }
function d1(s: S): void { d2(s); }
function d2(s: S): void { d3(s); }
function d3(s: S): void { d4(s); }
function d4(s: S): void { d5(s); }
function d5(s: S): void { d6(s); }
function d6(s: S): void { d7(s); }
function d7(s: S): void { d8(s); }
function d8(s: S): void { d9(s); }
function d9(s: S): void { d10(s); }
function d10(s: S): void { d11(s); }
function d11(s: S): void { d12(s); }
function d12(s: S): void { d13(s); }
function d13(s: S): void { d14(s); }
function d14(s: S): void { d15(s); }
function d15(s: S): void { d16(s); }
function d16(s: S): void { d17(s); }
function d17(s: S): void { d18(s); }
function d18(s: S): void { d19(s); }
function d19(s: S): void { d20(s); }
function d20(s: S): void { d21(s); }
function d21(s: S): void { d22(s); }
function d22(s: S): void { d23(s); }
function d23(s: S): void { d24(s); }
function d24(s: S): void { d25(s); }
function d25(s: S): void { d26(s); }
function d26(s: S): void { d27(s); }
function d27(s: S): void { d28(s); }
function d28(s: S): void { d29(s); }
function d29(s: S): void { d30(s); }
function d30(s: S): void { d31(s); }
function d31(s: S): void { d32(s); }
function d32(s: S): void { d33(s); }
function d33(s: S): void { d34(s); }
function d34(s: S): void { d35(s); }
function d35(s: S): void { d36(s); }
function d36(s: S): void { d37(s); }
function d37(s: S): void { d38(s); }
function d38(s: S): void { d39(s); }
function d39(s: S): void { d40(s); }
function d40(s: S): void { d41(s); }
function d41(s: S): void { d42(s); }
function d42(s: S): void { d43(s); }
function d43(s: S): void { d44(s); }
function d44(s: S): void { d45(s); }
function d45(s: S): void { d46(s); }
function d46(s: S): void { d47(s); }
function d47(s: S): void { d48(s); }
function d48(s: S): void { d49(s); }
function d49(s: S): void { d50(s); }
function d50(s: S): void { d51(s); }
function d51(s: S): void { d52(s); }
function d52(s: S): void { d53(s); }
function d53(s: S): void { d54(s); }
function d54(s: S): void { d55(s); }
function d55(s: S): void { d56(s); }
function d56(s: S): void { d57(s); }
function d57(s: S): void { d58(s); }
function d58(s: S): void { d59(s); }
function d59(s: S): void { d60(s); }
function d60(s: S): void { s.n++; }
class A { s: S; tag = "a"; constructor(s: S) { this.s = s; } }
class B { s: S; m = new Map<string, S>(); constructor(s: S) { this.s = s; } }
class C { l: S[] = []; f: ((s: S) => void) | null = null; constructor(s: S) { this.l.push(s); } }
function main() {
  const s = new S(); const a = new A(s); const b = new B(s); const c = new C(s); 
  const f = shared(() => { d0(a.s); return a.s.n; });
  const g = shared(() => { d20(b.s); return b.s.n; });
  const h = shared(() => { d40(c.l[0]!); return c.l[0]!.n; });
  console.log(f(), g(), h(), s.n);
}
main();
