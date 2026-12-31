// The names of velvet/core and velvet/web for the page's half, which is TypeScript: the same words and rules as
// core/src/*.velt, where they are explained. tests/ holds a file that both check.

export interface Model<T> { value: T; peek(): T }
export declare class Signal<T> implements Model<T> { constructor(value: T); value: T; peek(): T }
export declare class Computed<T> { readonly value: T }
type Prim = string | number | boolean | bigint | symbol | null | undefined;
/**
 * An object literal as itself, followed at any depth; a list, a text, a number … in a `Signal`. An object of a class goes in
 * as a field, `signal({ cart })`: tsc can't tell its type from a literal's. The field is
 * followed, not what is in the cart: that is the cart's own signals.
 */
export type SignalOf<T> = [T] extends [Prim | readonly any[] | ((...a: any[]) => any) | Map<any, any> | Set<any> | Date] ? Signal<Wide<T>> : T;
type Wide<T> = T extends string ? string : T extends number ? number : T extends boolean ? boolean : T;

/** What JSX gives. */
export interface Part { readonly __part: true }
export type Child = Part | Child[] | string | number | boolean | null | undefined;
export type Key = string | number;
export type Hook = () => unknown;
export declare class Ref<T> { current: T | null }
export declare function ref<T>(): Ref<T>;

export declare namespace Define {
  type Slot<N extends string, V = void> = { __slots?: { [K in N]?: [V] extends [void] ? () => Child : (value: V) => Child } };
  type Expose<T> = { __exposed?: T };
  type Model<T> = { __model?: T };
}
export type SlotsOf<P> = P extends { __slots?: infer S } ? NonNullable<S> : {};
export type ExposedOf<P> = P extends { __exposed?: infer T } ? NonNullable<T> : never;
export type Bound<T> = Model<T> | (() => T);
type ModelIn<P> = P extends { __model?: infer T } ? Exclude<T, undefined> : never;
type Declares = "__slots" | "__exposed" | "__model";
type More<P> = { [K in keyof P as K extends Declares ? never : K]: P[K] } & ("__slots" extends keyof P ? { slots?: SlotsOf<P>; children?: Child } : {}) & ("__exposed" extends keyof P ? { ref?: Ref<ExposedOf<P>> } : {});
export type Tag<P> = Declares & keyof P extends never ? P : More<P> & ("__model" extends keyof P ? { model: Bound<ModelIn<P>> } : {});
export type Props<P> = Declares & keyof P extends never ? P : More<P> & ("__model" extends keyof P ? { model: Model<ModelIn<P>> } : {});
export type Slots<P> = { default?: () => Child } & SlotsOf<P>;

export type DataKey = string | (string | number | boolean | null)[] | null;
export type Keyed = DataKey | (() => DataKey);
export interface AsyncState<T> {
  readonly state: "idle" | "pending" | "ready" | "refreshing" | "errored";
  readonly value: T | undefined;
  readonly error: Error | null;
  refresh(): void;
  match<R = Child>(arms: { idle?: () => R; pending?: () => R; error?: (error: Error, retry: () => void) => R; ready: (value: T) => R }): R | undefined;
}
export declare class Injectable<T> { readonly name: string }
export interface StoreContext {
  signal<T>(value: T): SignalOf<T>;
  computed<T>(make: () => T): Computed<T>;
  effect(run: (onCleanup: (end: () => void) => void) => void): void;
  watch<T>(source: () => T, run: (now: T, before: T) => void): void;
  inject<T>(what: Injectable<T>): T;
}
export declare function defineInjectable<T>(name: string, make?: (cx: StoreContext) => T): Injectable<T>;

/** Something begun before it is shown: core/src/begun.velt has the rules. */
export interface Begun extends Part { readonly ready: boolean; end(): void }
export interface Out { begins(): (child: Child) => Begun }
export interface Context<P> extends StoreContext {
  readonly out: Out;
  readonly props: Props<P>;
  readonly slots: Slots<P>;
  onCreated(run: Hook): void;
  onMounted(run: Hook): void;
  onUpdated(run: Hook): void;
  onUnmounted(run: () => void): void;
  onSleep(run: () => void): void;
  onWake(run: () => void): void;
  provide<T>(what: Injectable<T>, value: T): void;
  errorScope(options: { fallback?: (error: Error, retry: () => void) => Child; onError?: (error: Error) => void }): void;
  useData<T>(key: Keyed, load: (context: { signal: AbortSignal }) => Promise<T>, options?: { late?: boolean }): AsyncState<T>;
  expose(api: ExposedOf<P>): void;
}
/** `velvet/web`'s own: the core's and the page. */
export interface WebContext<P> extends Context<P> { readonly root: HTMLElement }

export declare function component<P = {}>(setup: (context: Context<P>) => () => Child): (props: Tag<P>) => Part;
export declare function webComponent<P = {}>(setup: (context: WebContext<P>) => () => Child): (props: Tag<P>) => Part;
export declare function untrack<T>(read: () => T): T;
export declare function view<A, B>(of: Model<A>, get: (a: A) => B, set: (b: B, old: A) => A): Model<B>;
export declare function trimmed(of: Model<string>): Model<string>;
export declare function numeric(of: Model<number>): Model<string>;
export declare function numberOrNull(of: Model<number | null>): Model<string>;
/** Takes over the server's page in `root`. */
export declare function hydrate(app: (props: {}) => Part, root: HTMLElement): void;
/** Shows `app` in an empty `root`; what is returned ends it. */
export declare function mount(app: (props: {}) => Part, root: HTMLElement): () => void;
