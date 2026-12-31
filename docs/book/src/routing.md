# Routing

```rust,no_run
# use ripplet::prelude::*;
# fn home() -> Div { div() }
# fn nav_bar() -> Div { div() }
# fn product(_: String) -> Div { div() }
# fn docs(_: String) -> Div { div() }
# fn not_found(_: &str) -> Div { div() }
RippletApp::new("Shop").run(|| {
    Router::new()
        .route("/", |_| home())
        .route("/products/:id", |p| product(p.get("id").unwrap()))
        .route("/docs/*path", |p| docs(p.get("path").unwrap()))
        .fallback(|p| not_found(p.path()))
        .layout(|page, _, _| ui::page().child(nav_bar()).child(page))
        .into_component()
})
# ;
```

* Patterns support static segments, `:param` and a trailing `*rest`. Routes
  match in the order they were added. Parameters and query values are
  percent-decoded (`+` is a space in query strings).
* `layout` wraps every page, like Next's `layout.tsx`.
* `link("/products/7")` is a clickable `div` that navigates; style it like any
  element.
* `use_navigator()` gives `push`, `replace`, `go_back`, `go_forward`,
  `location()`, `path()` and `is_active(prefix)` for highlighting nav items.
* `Params` has `get(name)`, `query(name)` and `path()`.

## Page state

Each **path** gets its own page instance. Navigating from `/products/1` to
`/products/2` starts the page fresh. A change of only the query string
(`/search?q=a` → `/search?q=b`) keeps the page, and its state, and passes the
new parameters.
