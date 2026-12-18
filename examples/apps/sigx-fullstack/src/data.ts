// The app's data: a small book catalog kept in memory by the server. Shared by the server
// functions, the JSON API and the pages (types only on the browser side).

export interface Book {
    id: number;
    title: string;
    author: string;
    year: number;
    likes: number;
}

/** What a form or `POST /api/books` sends: strings straight from the user. */
export interface BookInput {
    title: string;
    author: string;
    year: string;
}

/** One problem with an input field. */
export interface FieldError {
    field: string;
    message: string;
}

/** Checks a new book's fields; an empty list means the input is valid. */
export function validateBook(input: BookInput): FieldError[] {
    const errors: FieldError[] = [];
    const title = input.title.trim();
    const author = input.author.trim();
    if (title.length === 0) errors.push({ field: 'title', message: 'title is required' });
    else if (title.length > 120) errors.push({ field: 'title', message: 'title is too long' });
    if (author.length === 0) errors.push({ field: 'author', message: 'author is required' });
    const year = Number(input.year);
    if (!Number.isInteger(year) || year < 1000 || year > 2100) {
        errors.push({ field: 'year', message: 'year must be a whole number from 1000 to 2100' });
    }
    return errors;
}

/** The catalog. One instance lives in the server process. */
export class BookStore {
    private books: Book[] = [];
    private nextId = 1;

    constructor() {
        this.insert('The Left Hand of Darkness', 'Ursula K. Le Guin', 1969);
        this.insert('Kindred', 'Octavia E. Butler', 1979);
        this.insert('The Dispossessed', 'Ursula K. Le Guin', 1974);
        this.insert('Solaris', 'Stanisław Lem', 1961);
    }

    private insert(title: string, author: string, year: number): Book {
        const book: Book = { id: this.nextId, title, author, year, likes: 0 };
        this.nextId += 1;
        this.books.push(book);
        return book;
    }

    list(): Book[] {
        return this.books.map((b) => ({ ...b }));
    }

    get(id: number): Book | null {
        const book = this.books.find((b) => b.id === id);
        return book === undefined ? null : { ...book };
    }

    /** Adds a validated book; the caller checks `validateBook` first. */
    add(input: BookInput): Book {
        return { ...this.insert(input.title.trim(), input.author.trim(), Number(input.year)) };
    }

    like(id: number): number | null {
        const book = this.books.find((b) => b.id === id);
        if (book === undefined) return null;
        book.likes += 1;
        return book.likes;
    }
}
