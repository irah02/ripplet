//! `#[derive(Store)]` field-level stores.

use std::cell::Cell;
use std::rc::Rc;

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{mount, settle};

#[derive(Store, Clone, Debug, PartialEq)]
pub struct Brush {
    pub size: f32,
    pub color: String,
}

#[derive(Store, Clone, Debug, PartialEq)]
pub struct Doc {
    pub title: String,
    pub zoom: f32,
    #[store(nested)]
    pub brush: Brush,
}

#[derive(Store, Clone, Debug, PartialEq)]
struct Pair<T: Clone + PartialEq + 'static> {
    a: T,
    b: T,
}

fn doc() -> Doc {
    Doc { title: "Untitled".into(), zoom: 1.0, brush: Brush { size: 4.0, color: "black".into() } }
}

fn zoom_view(d: DocStore, renders: Rc<Cell<u32>>) -> Component {
    component(move || {
        move |_, _| {
            renders.set(renders.get() + 1);
            div().child(format!("{}", d.zoom.get()))
        }
    })
    // Cached: GPUI skips it unless a signal it read changed.
    .cached(gpui::StyleRefinement::default().size(px(40.)))
}

fn title_view(d: DocStore, renders: Rc<Cell<u32>>) -> Component {
    component(move || {
        move |_, _| {
            renders.set(renders.get() + 1);
            div().child(d.title.get())
        }
    })
    // Cached: GPUI skips it unless a signal it read changed.
    .cached(gpui::StyleRefinement::default().size(px(40.)))
}

#[gpui::test]
fn readers_of_one_field_ignore_the_others(cx: &mut TestAppContext) {
    let d = field_store(doc());
    let (zoom_renders, title_renders) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (z, t) = (zoom_renders.clone(), title_renders.clone());
    let cx = mount(cx, move || {
        let (z, t) = (z.clone(), t.clone());
        component(move || {
            let (z, t) = (z.clone(), t.clone());
            move |_, _| div().child(zoom_view(d, z.clone())).child(title_view(d, t.clone()))
        })
    });
    let before = (zoom_renders.get(), title_renders.get());
    d.title.set("Renamed".into());
    settle(cx);
    assert_eq!(zoom_renders.get(), before.0, "zoom view untouched by a title change");
    assert_eq!(title_renders.get(), before.1 + 1);
    d.brush.size.set(8.0);
    settle(cx);
    assert_eq!((zoom_renders.get(), title_renders.get()), (before.0, before.1 + 1), "nested field too");
}

#[gpui::test]
fn whole_value_get_set_and_undo(cx: &mut TestAppContext) {
    let _cx = mount(cx, || component(|| move |_, _| div()));
    let d = doc().into_store();
    assert_eq!(d.get_untracked(), doc());

    // set() writes only fields that differ: an effect on zoom doesn't re-run.
    let zoom_runs = Rc::new(Cell::new(0));
    let runs = zoom_runs.clone();
    effect(move || {
        d.zoom.get();
        runs.set(runs.get() + 1);
    });
    let mut next = doc();
    next.title = "Loaded".into();
    next.brush.color = "red".into();
    d.set(next.clone());
    assert_eq!(d.get_untracked(), next);
    assert_eq!(zoom_runs.get(), 1, "zoom unchanged, effect not re-run");

    let history = UndoHistory::new();
    d.track(&history);
    history.transact("Edit", || {
        d.zoom.set(3.0);
        d.brush.size.set(1.0);
    });
    history.undo();
    assert_eq!((d.zoom.get_untracked(), d.brush.size.get_untracked()), (1.0, 4.0), "nested fields tracked");

    let p = field_store(Pair { a: 1u8, b: 2 });
    p.b.set(5);
    assert_eq!(p.get_untracked(), Pair { a: 1, b: 5 });
}
