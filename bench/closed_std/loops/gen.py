B='''function main() {
  const s = "the year 2024 and 1999, then 7 more and 12-34".repeat(4);
  let n = 0;
  const re = /(\\d+)-?(\\d*)/g;
  const one = /(\\d+)-?(\\d*)/;
  for (let i = 0; i < %d; i++) {
    %s
  }
  console.log(n);
}
main();
'''
for k,(c,x) in {'matchg':(60000,'n += (s.match(re) ?? []).length;'),'match1':(300000,'n += (s.match(one) ?? []).length;'),'all':(40000,'for (const m of s.matchAll(re)) n += m.index;'),'repl':(60000,'n += s.replace(re, "<$2>").length;'),'replfn':(40000,'n += s.replace(re, (m) => m + "!").length;'),'split':(60000,'n += s.split(re).length;'),'search':(400000,'n += s.search(one);'),'test':(800000,'if (one.test(s)) n += 1;'),'exec':(400000,'const m = one.exec(s); if (m != null) n += m[1].length;'),'new':(40000,'n += new RegExp("a+(b)" + (i % 7)).source.length;'),'escape':(300000,'n += RegExp.escape(s).length;')}.items(): open(f'/home/user/b9/sp/m/m_{k}.velt','w').write(B%(c,x))
