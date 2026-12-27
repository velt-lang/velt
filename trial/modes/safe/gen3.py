import itertools
H='''class W { r: ReadableStreamDefaultReader<string>; last: string = "none"; seen: string[] = []; constructor(r: ReadableStreamDefaultReader<string>) { this.r = r; } }
const held: W[] = []; const all: W[] = []; let made: number = 0;
'''
F={'pull':'function pull(c: ReadableStreamDefaultController<string>): void { made += 1; if (made > 6) { c.close(); return; } c.enqueue("chunk" + made); if (all.length > 0) { all[0].seen = ["pulled" + made]; } }',
'next':'async function next(w: W, k: number): Promise<string> { const x = await w.r.read(); const v = x.done ? "end" : (x.value ?? ""); w.last = "l" + v; w.seen.push(v); return k > 0 ? await keep(w, k - 1) : v; }',
'keep':'async function keep(w: W, k: number): Promise<string> { held.push(w); return await go(w, w, w.seen, k); }',
'go':'async function go(a: W, b: W, s: string[], k: number): Promise<string> { const was = b.last; const v = await next(a, k); let t = ""; for (const x of s) { t += x + ","; } return v + "/" + was + "/" + b.last + "/" + t + s.length; }'}
M='''async function main1(): Promise<void> { const st = new ReadableStream<string>({ pull: (c) => { pull(c); } }); const w = new W(st.getReader()); all.push(w); console.log(await go(w, w, w.seen, 2)); console.log(w.last, w.seen.join("|"), held.length, made); w.r.releaseLock(); }
await main1();
'''
for i,o in enumerate(itertools.permutations(F)): open(f'reader.{i}.ts','w').write(H+'\n'.join(F[x] for x in o)+'\n'+M)
