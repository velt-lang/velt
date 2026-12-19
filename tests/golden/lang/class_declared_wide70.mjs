// 70 declared fields in three classes that define fields: an 8-word order record, 7-bit ranks.
class P {
  a = 1;
  b = 1;
}
class Q extends P {
  c = 1;
}
class R extends Q {
  e = 1;
  f = 1;
}
const m = new R();
console.log(Object.keys(m).join(','), 'd1' in m);
m.r20 = 0;
m.p1 = 1;
m.q6 = 2;
m.p30 = 3;
m.r1 = 4;
m.q1 = 5;
m.p15 = 6;
m.r10 = 7;
m.q20 = 8;
m.p2 = 9;
m.p3 = 10;
m.p6 = 11;
m.p9 = 12;
m.p12 = 13;
m.p16 = 14;
m.p19 = 15;
m.p22 = 16;
m.p25 = 17;
m.p28 = 18;
m.q3 = 19;
m.q7 = 20;
m.q10 = 21;
m.q13 = 22;
m.q16 = 23;
m.q19 = 24;
m.r4 = 25;
m.r7 = 26;
m.r11 = 27;
m.r14 = 28;
m.r17 = 29;
console.log(Object.keys(m).join(','));
console.log(JSON.stringify(m));
delete m.p1;
delete m.r20;
delete m.q6;
console.log(Object.keys(m).join(','), 'p1' in m, 'r20' in m, 'q6' in m);
m.q6 = 100;
m.p1 = 100;
m.r4 = 100;
console.log(Object.keys(m).join(','));
console.log(JSON.stringify(m));
