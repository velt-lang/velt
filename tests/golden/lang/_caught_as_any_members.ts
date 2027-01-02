// The same in a TypeScript file (caught_as_any_members.velt).
class Reply<T> extends Error {
  data: T;

  constructor(data: T) {
    super("reply");
    this.data = data;
  }
}

export function inTypeScript(): void {
  try {
    throw { cause: 2, stack: 8 };
  } catch (e) {
    console.log((e as any).cause, (e as any).stack, e.cause);
  }
  try {
    throw new Error("y", { cause: { name: "m" } });
  } catch (e) {
    console.log((e as any).cause.name, (e as any).cause?.name);
    const kept = (e as any).cause;
    console.log(kept.name);
  }
  try {
    throw new Reply({ x: 2 });
  } catch (e) {
    console.log((e as any).data.x, e instanceof Reply ? (e as any).data.x : 0);
  }
}
