import { component, useHead } from "sigx";
import { isServerFnError } from "@sigx/server";
import { addBook } from "../api.server";
import { useRouter } from "../router";

interface Issue {
  message: string;
}

/** A form that adds a book through a server function and shows its validation errors. */
export const NewBook = component(({ signal }) => {
  const router = useRouter();
  const form = signal({ title: "", author: "", year: "", errors: [] as string[], busy: false });
  useHead({ title: "New book" });

  const submit = async (): Promise<void> => {
    form.busy = true;
    try {
      const book = await addBook({ title: form.title, author: form.author, year: form.year });
      form.errors = [];
      router.navigate(`/books/${book.id}`);
    } catch (e) {
      const data = isServerFnError(e) ? (e.data as ({ issues?: Issue[] } | undefined)) : undefined;
      form.errors = data?.issues?.map((i) => i.message) ?? [String((e as Error).message)];
    } finally {
      form.busy = false;
    }
  };

  return () => (
    <section>
      <h1>New book</h1>
      <form
        class="new-book"
        onSubmit={(e) => {
          (e as Event).preventDefault();
          void submit();
        }}
      >
        <label>
          Title{" "}
          <input
            name="title"
            value={form.title}
            onInput={(e) => {
              form.title = (e.target as HTMLInputElement).value;
            }}
          />
        </label>
        <label>
          Author{" "}
          <input
            name="author"
            value={form.author}
            onInput={(e) => {
              form.author = (e.target as HTMLInputElement).value;
            }}
          />
        </label>
        <label>
          Year{" "}
          <input
            name="year"
            value={form.year}
            onInput={(e) => {
              form.year = (e.target as HTMLInputElement).value;
            }}
          />
        </label>
        <button type="submit" disabled={form.busy}>
          Add
        </button>
      </form>
      {form.errors.length > 0 && (
        <ul class="errors">
          {form.errors.map((m) => (
            <li>{m}</li>
          ))}
        </ul>
      )}
    </section>
  );
});
