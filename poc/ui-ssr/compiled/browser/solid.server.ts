import { createComponent, generateHydrationScript, renderToString } from "solid-js/web";
import { Shelf } from "./solid.tsx";
import type { Book } from "./data";
export const html = (books: Book[]): string => renderToString(() => createComponent(Shelf, { books }));
export const head = (): string => generateHydrationScript();
