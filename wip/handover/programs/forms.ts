function thrower(a: string, b: string): number { throw new Error("named"); }
class C { m(a: string, b: string): number { throw new Error("method"); } }
const words = (): string[] => ["b" + String(words.length), "c" + String(1), "a" + String(2)];
const inner = (a: string, b: string): number => { throw new Error("const"); };
function param(xs: string[], cmp: (a: string, b: string) => number): string[] { try { xs.sort(cmp); } catch (e) { console.log("inside", (e as Error).message); } return xs; }
function outside(xs: string[], cmp?: (a: string, b: string) => number): string[] { return xs.sort(cmp); }
function by(k: number): (a: string, b: string) => number { return (a, b) => { if (k > 0) throw new Error("made"); return 0; }; }
const c = new C();
function go(what: string, f: (xs: string[]) => void): void { const xs = words(); try { f(xs); console.log(what, "passed", xs); } catch (e) { console.log(what, (e as Error).message, xs); } }
go("written", (xs) => { xs.sort((a, b) => { throw new Error("w"); }); });
go("const", (xs) => { xs.sort(inner); });
go("named", (xs) => { xs.sort(thrower); });
go("method", (xs) => { xs.sort((a, b) => c.m(a, b)); });
go("param", (xs) => { param(xs, thrower); });
go("optional", (xs) => { outside(xs, thrower); });
go("optional none", (xs) => { outside(xs); });
go("made", (xs) => { xs.sort(by(1)); });
go("cond", (xs) => { xs.sort(xs.length > 2 ? thrower : inner); });
go("sorted", (xs) => { console.log(xs.toSorted(thrower)); });
const u: (number | undefined)[] = [3, undefined, 1];
function un(xs: (number | undefined)[], cmp: (a: number | undefined, b: number | undefined) => number): void { xs.sort(cmp); }
un(u, (a, b) => { if (a === undefined || b === undefined) throw new Error("saw"); return a - b; }); console.log(u);
const n = [3, 1, 2]; function ns(xs: number[], cmp?: (a: number, b: number) => number): number[] { return xs.sort(cmp); }
console.log(ns(n.slice(), (a, b) => b - a), ns(n.slice(), () => NaN));
