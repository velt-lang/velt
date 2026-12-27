interface Kf { id: number; f(): number; extra?: number }
type Rec = { id: number; opt?: string; f?: () => number }
interface Id { id: number }
interface IdOpt { id: number; opt?: string }
interface IdF { id: number; f?(): number }
class K implements Kf { id = 3; f(): number { return this.id * 2 } extra = 1 }
const r: Rec = { id: 1 }; const r2: Rec = { id: 2, opt: 'o', f: () => 9 }
const s = (x: IdOpt): string => x.id + (x.opt ?? '-')
const t = (x: IdF): string => x.id + ':' + (x.f?.() ?? '-')
console.log(s(r), s(r2), t(r), t(r2))
const ids: Id[] = [r, r2, { id: 4 }];
const kf: Kf = new K(); console.log(kf.f(), kf.extra)
console.log(ids.map((x) => x.id).join(), r.id)
const any1: Id = ids[2]; console.log(t(r2), JSON.stringify(ids[1]))
const m: Record<string, Id> = { a: r, b: { id: 6 } }; for (const k in m) console.log(k, m[k].id)
