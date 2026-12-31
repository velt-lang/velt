import { signal } from "ui";

/** The likes given on this visit: shared by the header and the pages. */
export class Likes {
  readonly count = signal(0);

  add(): void {
    this.count.value += 1;
  }
}

export function likes(): Likes {
  return new Likes();
}
