import { component, computed, numeric, Radio, Select, signal, TextArea, Tick, trimmed, type Signal } from "ui";

/** A field of one's own: the signal is the prop, two-way without more. */
const Field = component<{ label: string; model: Signal<string>; error?: string }>((props) => () => (
  <label>
    {props.label} <input name={props.label} model={trimmed(props.model)} />
    {props.error !== undefined && <span class="error">{props.error}</span>}
  </label>
));

export const Inputs = component(() => {
  const name = signal("Ada");
  const age = signal(36);
  const about = signal("Two\nlines & <more>");
  const plan = signal("small");
  const country = signal("se");
  const news = signal(true);
  const likes = signal(["tea"]);
  const sent = signal("");
  const wrong = computed(() => (name.value === "" ? "A name, please" : undefined));
  const all = computed(
    () => `${name.value}|${age.value}|${about.value.length}|${plan.value}|${country.value}|${news.value}|${likes.value.join("+")}`,
  );
  return () => (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        if (wrong.value === undefined) {
          sent.value = all.value;
        }
      }}
    >
      <Field label="name" model={name} error={wrong.value} />
      <label>
        Age <input name="age" type="number" model={numeric(age)} />
      </label>
      <TextArea name="about" model={about} />
      <label>
        <Radio name="plan" value="small" model={plan} /> Small
      </label>
      <label>
        <Radio name="plan" value="large" model={plan} /> Large
      </label>
      <Select name="country" model={country} options={[{ value: "no", label: "Norway" }, { value: "se", label: "Sweden" }]} />
      <label>
        <input name="news" type="checkbox" model={news} /> News
      </label>
      <Tick name="likes" value="tea" model={likes} />
      <Tick name="likes" value="coffee" model={likes} />
      <p id="all">{all.value}</p>
      <p id="sent">{sent.value}</p>
      <button type="submit" disabled={wrong.value !== undefined}>Send</button>
      <button type="button" id="reset" onClick={() => { name.value = "Grace"; plan.value = "large"; country.value = "no"; news.value = false; likes.value = ["coffee"]; }}>Set</button>
    </form>
  );
});
