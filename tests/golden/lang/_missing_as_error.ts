// The TypeScript side of missing_as_error.velt.
class Store {
  err: Error = null as any;

  ok(): boolean {
    return !this.err;
  }
}

interface Result {
  error?: Error;
}

/** A missing error of an `any` is missing, not an error that carries `undefined`. */
export function missing(): void {
  console.log("field", new Store().ok());
  const o: any = { data: 1, none: null, error: new Error("e") };
  const a = o.nothing as (Error | undefined);
  const b = o.none as Error | null;
  const c: Error | undefined = o.nothing;
  const d = o.error as Error | null;
  console.log(a === undefined, b === null, c === undefined, d === o.error);
  console.log(a ? "failed" : "fine", b ? "failed" : "fine", d ? "failed" : "fine");
  const r = { data: 1 } as any as Result;
  console.log(r.error ? "failed" : "fine");
  const n: any = null;
  done(n, 3);
  let last: any = "a";
  try {
    throw last;
  } catch (e) {
    last = null;
    const kept: Error | null = last;
    console.log(kept ? "failed" : "fine", typeof (e as Error | null));
  }
}

function done(err: Error, v: number): void {
  console.log(err ? "failed" : "fine", v);
}
