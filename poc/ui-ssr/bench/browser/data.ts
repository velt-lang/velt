export interface Item { id: number; title: string; likes: number }
const words = ["red", "small", "quiet", "old", "bright", "table", "river", "house", "lamp", "garden"];
export const items = (n: number, from = 0): Item[] =>
  Array.from({ length: n }, (_, i) => ({ id: from + i + 1, title: `${words[(i * 7) % 10]} ${words[(i * 3 + 5) % 10]} ${from + i + 1}`, likes: i % 5 }));
/** What each model gives the harness. */
export interface Bench {
  /** Makes the rows in an empty root, or takes over what is there. */
  rows(root: HTMLElement, n: number, hydrate: boolean): Ops;
  tree(root: HTMLElement): (text: string) => void;
  /** The tree of plain functions, where that is another thing. */
  plain?(root: HTMLElement): (text: string) => void;
  form(root: HTMLElement): void;
}
export interface Ops {
  mark(s: string): void;
  filter(s: string): void;
  tenth(): void;
  swap(): void;
  add(n: number): void;
  clear(): void;
}
declare global { interface Window { bench: Bench } }
