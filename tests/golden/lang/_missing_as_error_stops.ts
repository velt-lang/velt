// The TypeScript side of missing_as_error_stops.velt.
/** Where the type has no room for it, a missing one that is read stops there. Node goes on to `err.message`. */
export function required(): void {
  const o: any = { data: 1 };
  try {
    const err = o.error as Error;
    console.log(err.message);
  } catch (e) {
    console.log(e instanceof TypeError, (e as Error).message);
  }
}
