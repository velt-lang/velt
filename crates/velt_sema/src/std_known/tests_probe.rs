//! The std modules the tests of [`super`] look at.

/// A std module of the tests, one function per reason.
pub(super) const PROBE: &str = r#"
import { helperThrows, helperPlain } from "./probe_other";

export class ProbeError extends Error {}

export interface Thing { act(): void throws ProbeError }

export class Base {
  n = 0;
  step(): number throws ProbeError { if (this.n > 3) { throw new ProbeError("n"); } return this.n; }
  twice(): number throws ProbeError { return this.step() + this.step(); }
}

export function plain(n: number): number { return n + 1; }
export function throwsOne(n: number): number { if (n > 3) { throw new ProbeError("n"); } return n; }
export function callsOne(n: number): number { return throwsOne(n) + plain(n); }
export function callsOther(n: number): number { return helperThrows(n) + helperPlain(n); }
export function recursive(n: number): number { return n < 1 ? throwsOne(n) : recursive(n - 1); }
export function textOfError(): string { return new ProbeError("n").toString(); }
export function usesBase(b: Base): number throws ProbeError { return b.step(); }
export function changes(xs: number[]): void { xs.push(1); }
export function points(s: string): number { return [...s].length as number; }
export function callsPoints(s: string): number { return points(s) + 1; }

export function throughInterface(t: Thing): void { t.act(); }
export function throughValue(f: () => void): void { f(); }
export function throughAny(a: any): any { return a.x(); }
export function generic<T>(x: T): T { return x; }
export function walks(xs: Iterable<number>): number { let n = 0; for (const x of xs) { n += x; } return n; }
export function holdsCode(xs: (() => void)[]): number { return xs.length as number; }
export function holdsPromise(p: Promise<number>[]): number { return p.length as number; }
export async function awaits(p: Promise<number>): Promise<number> { return await p; }
export async function awaitsOwn(): Promise<number> { return await one(); }
async function one(): Promise<number> { return 1; }

export function plainText(s: string, n?: number, up: boolean = false): string { return up || (n ?? 1) > 2 ? s : "no"; }
export function callsPlain(n: number): number { return plain(n) + plain(n); }
export function inAny(n: number): number { const held: any = n; return held === 1 ? 1 : 2; }
export function toAny(n: number): number { return inAny(n); }
export function inRecord(n: number): number { const r: Record<string, number> = {}; r["n"] = n; return r["n"]; }
export function toRecord(n: number): number { return inRecord(n); }
export function* counts(n: number): Generator<number> { try { yield n; } catch (e) { yield 0; } }
export function toCounts(n: number): Generator<number> { return counts(n); }
export function inObject(n: number): number { const o = { n }; return o.n; }
export function toObject(n: number): number { return inObject(n) + plain(n); }

export function asks(f: (n: number) => boolean): boolean { return f(1); }
export function asksMaybe(f: ((n: number) => boolean) | null = null): boolean { return f != null ? asks(f) : false; }
export function isOne(n: number): boolean { return n === 1; }
export function gives(n: number): boolean { return asks((x) => x === n); }
export function givesNone(n: number): boolean { return asksMaybe(); }
export function givesNamed(n: number): boolean { const same = (x: number) => x === n; return asks(isOne) && asks(same); }
export function givesOn(f: (n: number) => boolean): boolean { return asks((x) => asks((y) => f(x + y))); }
export function givesGiven(n: number): boolean { return givesOn((x) => x > n); }
export function givesOpen(n: number): boolean { return asks((x) => { throughValue(() => {}); walks([] as Iterable<number>); return x === n; }); }
export let heldFn: (n: number) => boolean = isOne;
export function givesHeld(n: number): boolean { return asks(heldFn); }
export function swaps(f: (n: number) => boolean): boolean { const other = () => { f = heldFn; }; other(); return asks((x) => f(x)) && f(1); }
export function givesSwaps(n: number): boolean { return swaps(isOne); }
export function byDefault(f: (n: number) => boolean = heldFn): boolean { return f(1); }
export function givesDefault(n: number): boolean { return byDefault(); }
export function givesUndefined(n: number): boolean { return byDefault(undefined); }
export function handsOn(f?: (n: number) => boolean): boolean { return byDefault(f); }
export function givesNothing(n: number): boolean { return handsOn(); }
export function writesInFor(f: (n: number) => boolean): boolean { for (f of [heldFn]) { f(1); } return f(1); }
export function givesInFor(n: number): boolean { return writesInFor(isOne); }
export function writesApart(f: (n: number) => boolean): boolean { [f] = [heldFn]; return f(1); }
export function givesApart(n: number): boolean { return writesApart(isOne); }
export function wraps<F extends (n: number) => boolean>(f: F): boolean { return asks(f); }
export function givesWraps(n: number): boolean { return wraps(isOne); }
export function givesWrapsHeld(n: number): boolean { return wraps(heldFn); }
export function either(f: string | ((n: number) => boolean)): boolean { return typeof f === "function" ? f(1) : false; }
export function givesEither(n: number): boolean { return either(heldFn); }
export function writesLater(f: (n: number) => boolean): boolean { let is = false; for (let i = 0; i < 2; i++) { is = f(i); try { is = f(1); } catch (e) { f = heldFn; } } return is; }
export function givesLater(n: number): boolean { return writesLater(isOne); }
export interface Asked { ask(n: number): boolean; }
export class AskedHeld implements Asked { ask(n: number): boolean { return heldFn(n); } }
export function inValue<T extends Asked>(x: T): boolean { return x.ask(1); }
export function givesInValue(n: number): boolean { return inValue(new AskedHeld()); }
export function inList(fs: ((n: number) => boolean)[]): boolean { return fs[0]!(1); }
export function givesInList(n: number): boolean { return inList([heldFn]); }
export function asksAgain(f: (n: number) => boolean, n: number): boolean { return n > 0 ? asksAgain(heldFn, n - 1) : f(n); }
export function givesAgain(n: number): boolean { return asksAgain(isOne, n); }

export class Cell<T> { constructor(public held: T) {} }
export class CellOf<T> extends Cell<T> {}
export class Counter { at: Cell<number> = new Cell<number>(0); last: CellOf<string>[] = []; }
export class Queue { due: Cell<() => void>[] = []; }
export function inField(c: Counter): number { return c.at.held; }
export function codeInField(q: Queue): number { return q.due.length as number; }
export function cellOfCode(c: CellOf<() => void>): number { return 1; }
export function cellOfOwn<T>(c: CellOf<T>): number { return 1; }

export class Kept {
  constructor(public xs: number[]) { this.put(1); }
  put(n: number): void { this.xs.push(n); }
  given(): number[] { return this.xs; }
  copied(): number[] { return this.given().slice(); }
  itself(): Kept { return this; }
}
export class Listed { constructor() { listed.push(this); } }
let listed: Listed[] = [];
let counted = 0;
export function usesState(): number { counted++; return counted; }
export function reachesState(n: number): number { return usesState() + n; }
export function callsReaching(n: number): number { return reachesState(n); }
export class Counts { [Symbol.dispose](): void { counted++; } }
export function endsCounts(n: number): number { const c = new Counts(); c[Symbol.dispose](); return n; }
export function callsEnding(n: number): number { return endsCounts(n); }
// The check follows no drop in a body of std's: this one is left out.
export function dropsCounts(n: number): number { const c = new Counts(); return n; }
export function makes(n: number): number[] { return [n]; }
export function makesToo(n: number): number[] { return makes(n); }
export function givesBack(xs: number[]): number[] { return xs; }
"#;

pub(super) const OTHER: &str = r#"
export class OtherError extends Error {}
export function helperThrows(n: number): number { if (n > 5) { throw new OtherError("n"); } return n; }
export function helperPlain(n: number): number { return n; }
"#;
