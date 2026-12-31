export interface Book {
  readonly id: number;
  readonly title: string;
  readonly author: string;
  readonly year: number;
  readonly likes: number;
}

const names = ["Le Guin", "O'Brien", "Lindgren", "Borges & Casares", "Morrison"];
export function makeBooks(n: number): Book[] {
  return Array.from({ length: n }, (_, i) => ({ id: i + 1, title: `Book number ${i + 1}`, author: names[i % 5], year: 1950 + (i % 70), likes: i % 13 }));
}

/** What a page offers to the harness (run.mjs). */
export interface Page {
  mount(root: HTMLElement, books: Book[]): void;
  hydrate(root: HTMLElement, books: Book[]): void;
  setBooks(change: (books: Book[]) => Book[]): void;
  select(id: number): void;
  unmount(): void;
}
