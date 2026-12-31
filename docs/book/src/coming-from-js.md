# Coming from React, Solid or Next.js

Ripplet's model is closest to **Solid**: components run their setup once and
fine-grained signals decide what updates. If you know React, the main shift is
that the component function does *not* re-run on every update; only its render
closure does, and only when something it read changed.

| You know | In Ripplet |
|---|---|
| `createSignal` / `useState` | `let count = signal(0)` (`Copy`; `get`, `set`, `update`) |
| `createMemo` / `useMemo` | `derived(move \|\| ..)`, `derived_with_previous(move \|prev\| ..)` |
| `createEffect` / `useEffect` | `effect(move \|\| ..)`, `watch(deps, f, immediate)` |
| cleanup function | `on_cleanup(move \|\| ..)` |
| component function | `component(\|\| { setup; move \|_, _\| render })` |
| props | function arguments, or `component_props(props, \|props\| ..)` |
| `key` | `.key(id)` |
| `<For each>` / `items.map` | `keyed(items, key, row)` |
| `createContext` / `useContext` | `provide_context(v)`, `use_context::<T>()` |
| `createResource` / React Query | `resource(source, fetcher)` |
| `<Suspense>` | `resource.view(loading, ready)` |
| `createStore` / Zustand | `store(state)`, `.select(..)`, `.field(..)` |
| `useReducer` / Redux | `reducer(initial, reduce)` → `(Store, Dispatch)` |
| React Hook Form | `form()`, `form.field(signal, rules)` |
| `localStorage` | `persisted("key", default)` |
| React Router / Next routing | `Router::new().route("/users/:id", ..)` |
| `<Link href>` | `link("/users/7")` |
| `useRouter()` | `use_navigator()` |
| `layout.tsx` | `Router::layout(..)` |
| `next/font` | `RippletApp::new(..).font(include_bytes!(..))` |
| React.memo | `.cached(style)` (see [Performance](performance.md)) |
| Testing Library | `ripplet::testing::{mount, click, type_text, press}` |

## Things that are different

* **No virtual DOM.** GPUI rebuilds element trees from views each frame they
  are dirty. Ripplet chooses *which* views are dirty; see
  [Performance](performance.md) for what that means in practice.
* **Rust closures capture by move.** Signals are `Copy`, so `move` closures
  just work. Non-`Copy` data that you need in several closures can be cloned
  before each closure or put in a signal.
* **Render must be cheap and pure.** GPUI may call render more often than you
  expect (for example on mouse down and up). Do work in setup, effects and
  event handlers, not in render.
