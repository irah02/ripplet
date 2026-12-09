use super::*;
use std::cell::Cell;

fn counter() -> (Rc<Cell<u32>>, impl Fn() + Clone) {
    let n = Rc::new(Cell::new(0));
    let n2 = n.clone();
    (n, move || n2.set(n2.get() + 1))
}

#[test]
fn signal_get_set_update() {
    let (_root, s) = Root::new(|| signal(1));
    assert_eq!(s.get(), 1);
    s.set(2);
    s.update(|v| *v += 10);
    assert_eq!(s.get(), 12);
}

#[test]
fn effect_reruns_on_change_and_tracks_dynamically() {
    let (runs, bump) = counter();
    let (_root, (flag, a, b)) = Root::new(|| {
        let flag = signal(true);
        let a = signal(0);
        let b = signal(0);
        effect(move || {
            bump();
            if flag.get() { a.track() } else { b.track() }
        });
        (flag, a, b)
    });
    assert_eq!(runs.get(), 1);
    a.set(1);
    assert_eq!(runs.get(), 2);
    b.set(1); // not a dependency yet
    assert_eq!(runs.get(), 2);
    flag.set(false);
    assert_eq!(runs.get(), 3);
    a.set(2); // no longer a dependency
    assert_eq!(runs.get(), 3);
    b.set(2);
    assert_eq!(runs.get(), 4);
}

#[test]
fn memo_is_lazy_cached_and_stops_propagation_when_equal() {
    let (computes, bump_c) = counter();
    let (effects, bump_e) = counter();
    let (_root, n) = Root::new(|| {
        let n = signal(1);
        let parity = derived(move || {
            bump_c();
            n.get() % 2
        });
        effect(move || {
            parity.track_for_test();
            bump_e();
        });
        n
    });
    assert_eq!((computes.get(), effects.get()), (1, 1));
    n.set(3); // parity still 1 -> memo recomputes, effect does not
    assert_eq!((computes.get(), effects.get()), (2, 1));
    n.set(4);
    assert_eq!((computes.get(), effects.get()), (3, 2));
}

impl<T: Clone + 'static> Memo<T> {
    fn track_for_test(&self) {
        let _ = self.get();
    }
}

#[test]
fn diamond_runs_effect_once() {
    let (runs, bump) = counter();
    let (_root, s) = Root::new(|| {
        let s = signal(1);
        let a = derived(move || s.get() + 1);
        let b = derived(move || s.get() * 2);
        effect(move || {
            let _ = a.get() + b.get();
            bump();
        });
        s
    });
    s.set(5);
    assert_eq!(runs.get(), 2);
}

#[test]
fn batch_coalesces_writes() {
    let (runs, bump) = counter();
    let (_root, (a, b)) = Root::new(|| {
        let a = signal(0);
        let b = signal(0);
        effect(move || {
            let _ = a.get() + b.get();
            bump();
        });
        (a, b)
    });
    batch(|| {
        a.set(1);
        b.set(1);
    });
    assert_eq!(runs.get(), 2);
}

#[test]
fn untrack_does_not_subscribe() {
    let (runs, bump) = counter();
    let (_root, s) = Root::new(|| {
        let s = signal(0);
        effect(move || {
            untrack(|| s.get());
            bump();
        });
        s
    });
    s.set(1);
    assert_eq!(runs.get(), 1);
}

#[test]
fn cleanup_runs_before_rerun_and_on_dispose() {
    let (cleanups, bump) = counter();
    let (root, s) = Root::new(|| {
        let s = signal(0);
        effect(move || {
            s.track();
            on_cleanup(bump.clone());
        });
        s
    });
    s.set(1);
    assert_eq!(cleanups.get(), 1);
    drop(root);
    assert_eq!(cleanups.get(), 2);
    assert!(!s.is_alive());
    s.set(2); // writing to a disposed signal is a no-op
}

#[test]
fn context_flows_to_detached_child_roots() {
    #[derive(Clone, PartialEq, Debug)]
    struct Theme(&'static str);
    let (_parent, owner) = Root::new(|| {
        provide_context(Theme("dark"));
        current_owner()
    });
    let (_child, theme) = Root::with_parent(owner, use_context::<Theme>);
    assert_eq!(theme, Some(Theme("dark")));
    let (_orphan, none) = Root::with_parent(None, use_context::<Theme>);
    assert_eq!(none, None);
}

#[test]
fn observer_invalidates_once_and_retracks() {
    let (invalidations, bump) = counter();
    let (_root, (s, other, obs)) = Root::new(|| (signal(0), signal(0), Observer::new(bump)));
    obs.track(|| s.get());
    s.set(1);
    s.set(2);
    // Not re-tracked yet: the second write still invalidates (state was reset
    // by the first notification), which a UI just coalesces into one frame.
    assert!(invalidations.get() >= 1);
    let before = invalidations.get();
    obs.track(|| other.get());
    s.set(3);
    assert_eq!(invalidations.get(), before);
    other.set(1);
    assert_eq!(invalidations.get(), before + 1);
}

#[test]
fn watch_reports_previous_value() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let seen2 = seen.clone();
    let (_root, s) = Root::new(|| {
        let s = signal(1);
        watch(move || s.get(), move |new, old| seen2.borrow_mut().push((*new, old.copied())), false);
        s
    });
    s.set(2);
    s.set(2);
    s.set(3);
    assert_eq!(*seen.borrow(), vec![(2, Some(1)), (3, Some(2))]);
}

#[test]
fn prop_reads_static_and_reactive() {
    let (_root, s) = Root::new(|| signal(String::from("a")));
    let p: Prop<String> = s.into();
    let q: Prop<String> = "fixed".into();
    s.set("b".into());
    assert_eq!(p.get(), "b");
    assert_eq!(q.get(), "fixed");
}

#[cfg(debug_assertions)]
#[test]
fn writing_a_signal_read_in_the_same_render_warns() {
    let count = signal(0);
    let observer = Observer::new(|| {});
    take_warnings();
    observer.track(|| {
        let n = count.get();
        count.set(n + 1); // render loop!
    });
    let warnings = take_warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("tests.rs"));

    // Writes from effects / handlers (no render observer) are fine.
    count.set(10);
    effect(move || {
        let _ = count.get();
    });
    assert!(take_warnings().is_empty());
}
