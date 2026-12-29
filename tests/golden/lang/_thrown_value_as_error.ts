// The TypeScript side of thrown_value_as_error.velt.
class MyError extends Error {
  code: number = 7;
}

function thrower(x: any): void {
  throw x;
}

function show(what: string, u: unknown): void {
  console.log(what, typeof u, u === "a");
}

function asserted(): void {
  const real = new Error("real");
  try {
    thrower(real);
  } catch (e) {
    console.log((e as Error).message, (e as Error) === real, (e as (Error | undefined)) === real);
  }
  try {
    thrower("a");
  } catch (e) {
    const x: Error = e as Error;
    const f = (q: Error) => q;
    console.log(x === e, e === x);
    show("variable", x);
    show("argument", f(e));
    show("or undefined", e as (Error | undefined));
    show("or null", e as Error | null);
  }
  try {
    thrower(null);
  } catch (e) {
    const x: unknown = e as Error;
    console.log(x);
  }
  try {
    thrower(undefined);
  } catch (e) {
    const x: unknown = e as Error;
    console.log(x);
  }
}

function retry(x: any): void {
  let last: Error | undefined;
  for (let i = 0; i < 2; i++) {
    try {
      thrower(x);
      return;
    } catch (e) {
      last = e as Error;
    }
  }
  throw last;
}

function rethrown(x: any): void {
  let last: Error | null = null;
  try {
    thrower(x);
  } catch (e) {
    last = e;
  }
  if (last) {
    throw last;
  }
}

function inFinally(x: any): void {
  let err: Error | undefined;
  try {
    thrower(x);
  } catch (e) {
    err = e as Error;
  } finally {
    if (err) {
      throw err;
    }
  }
}

async function rejects(x: any): Promise<number> {
  await null;
  throw x;
}

function logged(e: Error): number {
  show("by name", e);
  return 3;
}

/** The first error stays: the `TypeError` of a failed assertion to a class has it as its cause. */
function toMine(x: any): void {
  try {
    try {
      thrower(x);
    } catch (e) {
      // Node checks nothing here.
      console.log((e as MyError).code);
    }
  } catch (e) {
    console.log(e instanceof TypeError, typeof (e as any).cause, (e as any).cause === x);
  }
}

export async function run(): Promise<void> {
  asserted();
  try {
    retry("a");
  } catch (e) {
    show("retry", e);
  }
  try {
    rethrown("a");
  } catch (e) {
    show("kept", e);
  }
  try {
    inFinally("a");
  } catch (e) {
    show("finally", e);
  }
  const n = await rejects("a").catch((e: Error) => {
    show("handler", e);
    return 1;
  });
  console.log(n, await rejects(new Error("r")).catch((e: Error) => e.message.length));
  console.log(await rejects("a").catch(logged));
  try {
    await rejects("a").catch((e: Error) => {
      throw e;
    });
  } catch (e) {
    show("thrown on", e);
  }
  try {
    await rejects("a");
  } catch (e) {
    show("awaited", e as Error);
  }
}

export async function classes(): Promise<void> {
  try {
    thrower("a");
  } catch (e) {
    console.log((e as Error).message);
  }
  toMine("a");
  toMine(5);
  toMine(new RangeError("other"));
  toMine(new MyError("mine"));
  await rejects("a").catch((e: MyError) => e.code).catch((t: any) => {
    console.log(t instanceof TypeError, t.cause === "a");
    return 0;
  });
}
