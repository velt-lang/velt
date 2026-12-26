export interface T {
  a: number;
}

export async function read(x: T): Promise<number> {
  const c = x.a;
  return c;
}

// In a `.ts` file a caught error without a type is an `any`.
export async function untyped(g: T): Promise<void> {
  await read(g).catch((e) => {
    console.log("untyped handler", String(e.nope), e.message);
    return 0;
  });
  try {
    await read(g);
  } catch (e: any) {
    console.log("untyped catch", String(e.nope), e.message);
  }
}
