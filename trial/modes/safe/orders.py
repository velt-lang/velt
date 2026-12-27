import itertools
F={'read':'function read(c: C, k: i64): i64 { c.n += 1; return k > 0 ? step(c, k - 1) : c.n; }',
'step':'function step(c: C, k: i64): i64 { held.push(c); return c.h ? go(c.h, c.h, k) : 0; }',
'go':'function go(h: H, o: H, k: i64): i64 { return read(h.c, k) + o.m; }'}
for p in itertools.permutations(F):
  open('ord_'+'_'.join(p)+'.velt','w').write('class H { c: C; m: i64 = 0; constructor(c: C) { this.c = c; } }\nclass C { n: i64 = 0; h: H | null = null; }\nconst held: C[] = [];\n'+'\n'.join(F[x] for x in p)+'\nfunction main() { const h = new H(new C()); console.log(go(h, h, 2)); }\n')
