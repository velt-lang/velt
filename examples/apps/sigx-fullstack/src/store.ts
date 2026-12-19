import { BookStore } from "./data";

/** The process's catalog, shared by the server functions and the JSON API. */
export const store = new BookStore();
