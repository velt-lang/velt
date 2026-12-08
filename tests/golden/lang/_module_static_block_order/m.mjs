console.log("m top");
export let seen = 1;
class A {
  static v = seen + 1;
  static {
    console.log("A block", A.v);
  }
  static k = 3;
}
seen = 10;
console.log("m middle", seen);
class B {
  static {
    console.log("B block", seen);
  }
  static w = seen * 2;
}
console.log("m end", A.v, A.k, B.w);
export const av = A.v;
export const bw = B.w;
