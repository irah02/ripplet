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

#[test]
fn an_effect_that_retriggers_itself_is_stopped_not_left_to_freeze() {
    // The Quire Tags-panel bug, as it was before 2.0: clearing an already
    // empty selection on every run with a write that always notifies.
    // Without the guard this never returns.
    let (_root, (selected, runs)) = Root::new(|| (signal(None::<u32>), Rc::new(Cell::new(0u32))));
    #[cfg(debug_assertions)]
    take_warnings();
    let r = runs.clone();
    let _root2 = Root::new(move || {
        effect(move || {
            r.set(r.get() + 1);
            let _ = selected.get();
            untrack(|| selected.set_always(None));
        })
    });
    let after_first_update = runs.get();
    assert!(
        after_first_update > 1 && after_first_update <= runtime::RUNAWAY_ROUNDS + 1,
        "{after_first_update}"
    );
    #[cfg(debug_assertions)]
    {
        let warnings = take_warnings();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("tests.rs") && warnings[0].contains("re-ran"), "{}", warnings[0]);
    }
    // The app keeps working: a later change runs it again, still bounded,
    // and the same site isn't reported twice.
    selected.set(Some(1));
    assert!(runs.get() > after_first_update);
    #[cfg(debug_assertions)]
    assert!(take_warnings().is_empty());
}

#[test]
fn set_skips_an_unchanged_value_so_the_tags_panel_pattern_settles() {
    // The same effect with `set`: writing the value that is already there
    // notifies no one, so it runs once and stops.
    let (_root, (selected, runs)) = Root::new(|| (signal(None::<u32>), Rc::new(Cell::new(0u32))));
    let r = runs.clone();
    let _root2 = Root::new(move || {
        effect(move || {
            r.set(r.get() + 1);
            let _ = selected.get();
            untrack(|| selected.set(None));
        })
    });
    assert_eq!(runs.get(), 1);
    // A real change re-runs it; it clears the value (another real change, one
    // more run) and then settles.
    selected.set(Some(2));
    assert_eq!(runs.get(), 3);
    assert_eq!(selected.get_untracked(), None);
    selected.set(None);
    assert_eq!(runs.get(), 3, "an equal value re-runs nothing");
    selected.set_always(None);
    assert_eq!(runs.get(), 4, "set_always notifies regardless");
}

#[test]
fn an_effect_that_writes_only_on_change_settles_in_a_few_runs() {
    let (_root, (selected, runs)) = Root::new(|| (signal(Some(3u32)), Rc::new(Cell::new(0u32))));
    let r = runs.clone();
    let _root2 = Root::new(move || {
        effect(move || {
            r.set(r.get() + 1);
            if selected.get().is_some() {
                untrack(|| selected.set(None));
            }
        })
    });
    assert_eq!(runs.get(), 2, "one run to clear, one to see it cleared");
}

// ----- SignalMap ----------------------------------------------------------

#[test]
fn signal_map_notifies_only_readers_of_the_changed_key() {
    let (a_runs, bump_a) = counter();
    let (b_runs, bump_b) = counter();
    let (keys_runs, bump_keys) = counter();
    let (_root, map) = Root::new(|| {
        let map = signal_map::<&'static str, u32>();
        map.insert("a", 1);
        map.insert("b", 1);
        effect(move || {
            bump_a();
            map.get(&"a");
        });
        effect(move || {
            bump_b();
            map.get(&"b");
        });
        effect(move || {
            bump_keys();
            map.keys();
        });
        map
    });
    assert_eq!((a_runs.get(), b_runs.get(), keys_runs.get()), (1, 1, 1));

    map.update(&"a", |v| *v += 1);
    assert_eq!((a_runs.get(), b_runs.get(), keys_runs.get()), (2, 1, 1), "only a's reader");
    assert_eq!(map.get_untracked(&"a"), Some(2));

    map.insert("b", 5);
    assert_eq!((a_runs.get(), b_runs.get(), keys_runs.get()), (2, 2, 1), "replacing b: only b's reader");

    map.insert("c", 1);
    assert_eq!(keys_runs.get(), 2, "a new key notifies key readers");
    assert_eq!(map.keys(), vec!["a", "b", "c"], "insertion order");
}

#[test]
fn signal_map_readers_see_inserts_and_removals_of_their_key() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = seen.clone();
    let (_root, map) = Root::new(|| {
        let map = signal_map::<u32, String>();
        effect(move || s.borrow_mut().push(map.get(&7)));
        map
    });
    map.insert(7, "seven".into());
    map.update(&7, |v| v.push('!'));
    map.remove(&7);
    map.upsert(7, || "new".into(), |v| v.push('?'));
    assert_eq!(
        *seen.borrow(),
        vec![None, Some("seven".into()), Some("seven!".into()), None, Some("new?".into())]
    );
    assert!(!map.remove(&8));
    assert_eq!(map.len(), 1);
}

#[test]
fn signal_map_disposes_removed_entries() {
    let (_root, map) = Root::new(signal_map::<u32, u32>);
    map.insert(1, 1);
    let entry = untrack(|| map.signal(&1)).unwrap();
    assert!(entry.is_alive());
    map.remove(&1);
    assert!(!entry.is_alive(), "the entry's signal is freed");

    map.insert(2, 2);
    map.insert(3, 3);
    map.retain(|k, _| *k == 3);
    assert_eq!(map.keys(), vec![3]);
    map.clear();
    assert!(map.is_empty());
}

#[test]
fn cleanups_can_read_signals_of_their_own_scope() {
    let seen = Rc::new(Cell::new(0));
    let s = seen.clone();
    let (root, ()) = Root::new(move || {
        let count = signal(41);
        count.set(42);
        on_cleanup(move || s.set(count.get_untracked()));
    });
    drop(root);
    assert_eq!(seen.get(), 42);
}

#[test]
fn graph_reports_nodes_with_edges_locations_and_counts() {
    let line = line!() + 1;
    let (root, (count, double)) = Root::new(|| {
        let count = signal(1i32);
        let double = derived(move || count.get() * 2);
        effect(move || {
            double.get();
        });
        (count, double)
    });
    count.set(2);
    count.set(3);
    let graph = graph();
    let mine: Vec<_> = graph.iter().filter(|n| n.parent == Some(root.id())).collect();
    let signal = mine.iter().find(|n| n.kind == NodeKind::Signal).unwrap();
    let memo = mine.iter().find(|n| n.kind == NodeKind::Memo).unwrap();
    let effect = mine.iter().find(|n| n.kind == NodeKind::Effect).unwrap();

    assert_eq!(signal.type_name, "i32");
    assert_eq!(signal.location.unwrap().line(), line + 1);
    assert!(signal.location.unwrap().file().ends_with("tests.rs"));
    assert_eq!(memo.location.unwrap().line(), line + 2);
    assert_eq!(effect.location.unwrap().line(), line + 3);
    assert_eq!(signal.changes, 2, "two writes");
    assert_eq!(effect.changes, 3, "ran once, then once per write");

    assert_eq!(signal.subscribers, [memo.id]);
    assert_eq!(memo.sources, [signal.id]);
    assert_eq!(memo.subscribers, [effect.id]);
    assert_eq!(effect.sources, [memo.id]);
    assert_eq!(double.get_untracked(), 6);
    drop(root);
    assert!(graph_after_drop_is_smaller(graph.len()));
}

fn graph_after_drop_is_smaller(before: usize) -> bool {
    graph().len() < before
}

// ---------------------------------------------------------------------------
// Work counts: how many times things run, for the standard graph shapes.
// Deterministic, so CI can catch algorithmic regressions that timing on
// shared runners would miss in the noise.
// ---------------------------------------------------------------------------

fn runs(counter: &Rc<Cell<u32>>) -> u32 {
    counter.get()
}

#[test]
fn work_diamond_recomputes_each_node_once_per_write() {
    // a -> (b, c) -> d -> effect: one write runs each node exactly once.
    let (b_runs, c_runs, d_runs, e_runs) =
        (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)), Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (bc, cc, dc, ec) = (b_runs.clone(), c_runs.clone(), d_runs.clone(), e_runs.clone());
    let (_root, a) = Root::new(move || {
        let a = signal(1);
        let b = derived(move || {
            bc.set(bc.get() + 1);
            a.get() + 1
        });
        let c = derived(move || {
            cc.set(cc.get() + 1);
            a.get() * 2
        });
        let d = derived(move || {
            dc.set(dc.get() + 1);
            b.get() + c.get()
        });
        effect(move || {
            ec.set(ec.get() + 1);
            d.get();
        });
        a
    });
    assert_eq!((runs(&b_runs), runs(&c_runs), runs(&d_runs), runs(&e_runs)), (1, 1, 1, 1));
    a.set(2);
    assert_eq!(
        (runs(&b_runs), runs(&c_runs), runs(&d_runs), runs(&e_runs)),
        (2, 2, 2, 2),
        "no glitches, no double runs"
    );
}

#[test]
fn work_unchanged_memo_stops_propagation() {
    let downstream = Rc::new(Cell::new(0));
    let d = downstream.clone();
    let (_root, a) = Root::new(move || {
        let a = signal(1);
        let parity = derived(move || a.get() % 2);
        let after = derived(move || {
            d.set(d.get() + 1);
            parity.get() * 10
        });
        effect(move || {
            after.get();
        });
        a
    });
    assert_eq!(downstream.get(), 1);
    a.set(3); // parity unchanged: nothing below it runs
    a.set(5);
    assert_eq!(downstream.get(), 1);
    a.set(4);
    assert_eq!(downstream.get(), 2);
}

#[test]
fn work_batch_runs_an_effect_once_for_many_writes() {
    let effect_runs = Rc::new(Cell::new(0));
    let e = effect_runs.clone();
    let (_root, signals) = Root::new(move || {
        let signals: Vec<_> = (0..100).map(signal).collect();
        let all = signals.clone();
        effect(move || {
            e.set(e.get() + 1);
            let _: i32 = all.iter().map(|s| s.get()).sum();
        });
        signals
    });
    assert_eq!(effect_runs.get(), 1);
    batch(|| signals.iter().for_each(|s| s.update(|v| *v += 1)));
    assert_eq!(effect_runs.get(), 2, "100 writes in a batch, one run");
}

#[test]
fn work_chain_and_fan_out_are_linear() {
    // A 100-memo chain: one write recomputes each memo once.
    let (root, (source, last)) = Root::new(|| {
        let source = signal(0u64);
        let mut last = derived(move || source.get() + 1);
        for _ in 0..99 {
            let prev = last;
            last = derived(move || prev.get() + 1);
        }
        effect(move || {
            last.get();
        });
        (source, last)
    });
    let memo_runs = |root: &Root| -> u64 {
        graph()
            .iter()
            .filter(|n| n.parent == Some(root.id()) && n.kind == NodeKind::Memo)
            .map(|n| n.changes)
            .sum()
    };
    assert_eq!(memo_runs(&root), 100);
    source.set(1);
    assert_eq!(memo_runs(&root), 200, "one recompute per memo per write");
    assert_eq!(last.get_untracked(), 101);

    // 1000 effects on one signal: one write runs each once.
    let (fan, source) = Root::new(|| {
        let source = signal(0u64);
        for _ in 0..1000 {
            effect(move || {
                source.get();
            });
        }
        source
    });
    let effect_runs = |root: &Root| -> u64 {
        graph()
            .iter()
            .filter(|n| n.parent == Some(root.id()) && n.kind == NodeKind::Effect)
            .map(|n| n.changes)
            .sum()
    };
    assert_eq!(effect_runs(&fan), 1000);
    source.set(1);
    assert_eq!(effect_runs(&fan), 2000);
}

#[test]
fn work_disposal_frees_every_node() {
    let before = live_nodes();
    let (root, ()) = Root::new(|| {
        for i in 0..1000 {
            let s = signal(i);
            let m = derived(move || s.get() + 1);
            effect(move || {
                m.get();
            });
        }
    });
    assert_eq!(live_nodes(), before + 3001, "1000 × (signal, memo, effect) + the root");
    drop(root);
    assert_eq!(live_nodes(), before);
}

/// Runs `f`, swallowing its panic, as an error boundary does.
fn caught(f: impl FnOnce()) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    assert!(result.is_err(), "expected a panic");
}

#[test]
fn a_panic_inside_a_batch_does_not_stop_later_updates() {
    let runs = Rc::new(Cell::new(0));
    let (_root, s) = Root::new(|| {
        let s = signal(0);
        let runs = runs.clone();
        effect(move || {
            s.get();
            runs.set(runs.get() + 1);
        });
        s
    });
    caught(|| batch(|| panic!("in batch")));
    s.set(1);
    assert_eq!(runs.get(), 2, "the write after the panic runs the effect");
}

#[test]
fn a_panicking_effect_does_not_lose_the_effects_queued_after_it() {
    let seen = Rc::new(Cell::new(0));
    let (_root, (s, other)) = Root::new(|| {
        let (s, other) = (signal(0), signal(0));
        effect(move || {
            if s.get() == 1 {
                panic!("in effect");
            }
        });
        let seen = seen.clone();
        effect(move || seen.set(s.get()));
        (s, other)
    });
    caught(|| s.set(1));
    assert_eq!(seen.get(), 1, "the second effect saw the write at once");
    other.set(1);
    s.set(2);
    assert_eq!(seen.get(), 2);
}

#[test]
fn the_tracer_sees_every_run_end_even_by_panic_or_disposal() {
    use crate::{TraceEvent, set_tracer};
    let log = Rc::new(RefCell::new(Vec::new()));
    let (_root, n) = Root::new(|| signal(0));
    let sink = log.clone();
    set_tracer(Some(Rc::new(move |event| {
        sink.borrow_mut().push(match event {
            TraceEvent::Written { .. } => "write",
            TraceEvent::Started(_) => "start",
            TraceEvent::Finished { .. } => "end",
        });
    })));
    let slot: Rc<RefCell<Option<Root>>> = Rc::default();
    let inner = slot.clone();
    let (root, ()) = Root::new(move || {
        effect(move || {
            if n.get() == 1 {
                drop(inner.borrow_mut().take());
            }
        });
    });
    *slot.borrow_mut() = Some(root);
    n.set(1); // the effect disposes itself
    assert_eq!(std::mem::take(&mut *log.borrow_mut()), ["start", "end", "write", "start", "end"]);

    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        Root::new(|| effect(|| panic!("on purpose")));
    }));
    assert_eq!(std::mem::take(&mut *log.borrow_mut()), ["start", "end"]);

    set_tracer(None);
    n.set(2);
    assert!(log.borrow().is_empty(), "off");
}

/// What a panicking `f` said.
fn panic_of(f: impl FnOnce()) -> String {
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).expect_err("it should panic");
    let text = panic.downcast_ref::<String>().cloned();
    text.or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string())).unwrap()
}

#[test]
fn a_memo_that_panicked_runs_again() {
    let (_root, _) = Root::new(|| {
        let (a, fail) = (signal(1), signal(false));
        let m = derived(move || {
            let v = a.get();
            assert!(!fail.get_untracked(), "boom");
            v * 10
        });
        let after = derived(move || m.get() + 1);
        let (runs, bump) = counter();
        effect(move || {
            after.get();
            bump();
        });
        assert_eq!(after.get_untracked(), 11);
        fail.set(true);
        assert_eq!(panic_of(|| a.set(2)), "boom");
        for _ in 0..2 {
            assert_eq!(panic_of(|| _ = m.get_untracked()), "boom");
            assert_eq!(panic_of(|| _ = after.get_untracked()), "boom");
        }
        fail.set(false);
        assert_eq!(after.get_untracked(), 21);
        // The effect wasn't lost with the panic, not even if the value is
        // what it last saw.
        let before = runs.get();
        a.set(1);
        assert_eq!(runs.get(), before + 1);
        a.set(5);
        assert_eq!(runs.get(), before + 2);
    });
}

#[test]
fn a_panicking_cleanup_does_not_stop_the_others() {
    let before = live_nodes();
    let (cleaned, clean) = counter();
    let (root, _) = Root::new(|| {
        for i in 0..3 {
            let clean = clean.clone();
            on_cleanup(move || {
                clean();
                assert!(i != 1, "cleanup");
            });
            signal(i);
        }
        let clean = clean.clone();
        effect(move || on_cleanup(clean.clone()));
    });
    assert_eq!(panic_of(|| drop(root)), "cleanup");
    assert_eq!((cleaned.get(), live_nodes()), (4, before));

    // An effect goes on after the panic of its own cleanup.
    let (runs, bump) = counter();
    let (_root, s) = Root::new(|| {
        let s = signal(0);
        effect(move || {
            bump();
            let v = s.get();
            on_cleanup(move || assert!(v != 1, "cleanup"));
        });
        s
    });
    s.set(1);
    assert_eq!(panic_of(|| s.set(2)), "cleanup");
    s.set(3);
    assert_eq!(runs.get(), 4);
}

#[test]
fn what_an_effect_makes_after_disposing_itself_is_freed() {
    let (cleaned, clean) = counter();
    let (_root, (go, before)) = Root::new(|| {
        let go = signal(false);
        let me: Rc<Cell<Option<Effect>>> = Rc::default();
        let itself = me.clone();
        let before = live_nodes();
        me.set(Some(effect(move || {
            if go.get() {
                itself.get().unwrap().dispose();
                let s = signal(1);
                s.set(2);
                assert_eq!(s.get_untracked(), 2, "it works until the run ends");
                on_cleanup(clean.clone());
            }
        })));
        (go, before)
    });
    go.set(true);
    assert_eq!((cleaned.get(), live_nodes()), (1, before));
}

#[test]
fn a_long_chain_does_not_need_a_deep_stack() {
    let chain = || {
        let (_root, _) = Root::new(|| {
            let s = signal(0u32);
            let mut last = derived(move || s.get());
            for _ in 0..100_000 {
                let before = last;
                last = derived(move || before.get() + 1);
                last.get_untracked();
            }
            let (runs, bump) = counter();
            effect(move || {
                last.get();
                bump();
            });
            s.set(1);
            assert_eq!((last.get_untracked(), runs.get()), (100_001, 2));
        });
    };
    std::thread::Builder::new().stack_size(512 * 1024).spawn(chain).unwrap().join().unwrap();
}

#[test]
fn many_sources_are_each_tracked_once_and_let_go() {
    let (runs, bump) = counter();
    let (_root, (signals, few)) = Root::new(|| {
        let signals: Rc<Vec<_>> = Rc::new((0..1000).map(signal).collect());
        let few = signal(false);
        let read = signals.clone();
        effect(move || {
            bump();
            let n = if few.get() { 1 } else { read.len() };
            for s in read[..n].iter().chain(&read[..n]) {
                s.get();
            }
        });
        (signals, few)
    });
    signals[900].set(0);
    assert_eq!(runs.get(), 2);
    few.set(true);
    signals[900].set(1);
    assert_eq!(runs.get(), 3);
    signals[0].set(9);
    assert_eq!(runs.get(), 4);
}

#[test]
fn the_old_value_and_its_comparison_may_read_the_signal() {
    struct Reads(Rc<Cell<Option<Signal<Option<Reads>>>>>);
    impl Reads {
        fn read(&self) {
            self.0.get().unwrap().with_untracked(|_| ());
        }
    }
    impl PartialEq for Reads {
        fn eq(&self, _: &Self) -> bool {
            self.read();
            false
        }
    }
    impl Drop for Reads {
        fn drop(&mut self) {
            self.read();
        }
    }
    let (_root, _) = Root::new(|| {
        let me = Rc::new(Cell::new(None));
        let s = signal(Some(Reads(me.clone())));
        me.set(Some(s));
        s.set(Some(Reads(me.clone())));
        s.set_always(None);
        assert!(s.with(Option::is_none));
    });
}

#[test]
fn writing_a_signal_while_reading_it_says_which() {
    let (_root, s) = Root::new(|| signal(1));
    let said = panic_of(|| s.with(|_| s.set(2)));
    assert!(said.contains("inside its own `with`") && said.contains("tests.rs"), "{said}");
    s.set(3);
    assert_eq!(s.get(), 3);
}

#[test]
fn stopping_a_runaway_effect_spares_the_others() {
    let (ran, bump) = counter();
    let (_root, _) = Root::new(|| {
        let s = signal(0u64);
        effect(move || {
            s.set(s.get() + 1);
            effect(bump.clone());
        });
        assert!(ran.get() >= 1);
    });
}

#[test]
fn what_a_crashed_batch_wrote_shows_at_once() {
    let seen = Rc::new(Cell::new(0));
    let (_root, s) = Root::new(|| {
        let s = signal(0);
        let seen = seen.clone();
        effect(move || seen.set(s.get()));
        s
    });
    caught(|| {
        batch(|| {
            s.set(1);
            batch(|| {
                s.set(2);
                panic!("in batch");
            })
        })
    });
    assert_eq!(seen.get(), 2);
    // The batch's own panic is the one that goes on, not a later effect's.
    let (_root, ()) = Root::new(|| {
        effect(move || {
            if s.get() == 3 {
                panic!("in effect");
            }
        });
    });
    let panic = panic_of(|| {
        batch(|| {
            s.set(3);
            panic!("in batch");
        })
    });
    assert_eq!((panic.as_str(), seen.get()), ("in batch", 3));
}

#[cfg(debug_assertions)]
#[test]
fn state_made_for_a_dead_scope_warns() {
    take_warnings();
    let (root, owner) = Root::new(current_owner);
    with_owner(owner, || signal(1));
    drop(root);
    assert!(take_warnings().is_empty(), "alive");
    for make in [
        (|| _ = with_owner(None, || signal(1))) as fn(),
        // An effect that disposes itself: what it makes after that is freed.
        || {
            let slot: Rc<RefCell<Option<Root>>> = Rc::default();
            let inner = slot.clone();
            let (root, go) = Root::new(move || {
                let go = signal(false);
                effect(move || {
                    if go.get() {
                        drop(inner.borrow_mut().take());
                        signal(1);
                        on_cleanup(|| ());
                    }
                });
                go
            });
            *slot.borrow_mut() = Some(root);
            go.set(true);
        },
    ] {
        make();
        assert!(take_warnings().is_empty());
    }
    for _ in 0..2 {
        with_owner(owner, || signal(1));
    }
    let line = line!() - 2;
    let warnings = take_warnings();
    assert_eq!(warnings.len(), 1, "once per line: {warnings:?}");
    assert!(warnings[0].contains(&format!("tests.rs:{line}:")), "{}", warnings[0]);
    with_owner(owner, || on_cleanup(|| ()));
    assert_eq!(take_warnings().len(), 1);
}

#[test]
fn a_map_wakes_only_the_readers_of_the_key_that_changed() {
    let map = signal_map::<u32, u32>();
    let reads = Rc::new(RefCell::new(Vec::new()));
    let took = || {
        let mut took = std::mem::take(&mut *reads.borrow_mut());
        took.sort();
        took
    };
    let (_root, ()) = Root::new(|| {
        for key in 1..=2 {
            let r = reads.clone();
            effect(move || r.borrow_mut().push(format!("{key}={:?}", map.get(&key))));
            let r = reads.clone();
            effect(move || r.borrow_mut().push(format!("{key}?{}", map.contains_key(&key))));
            let r = reads.clone();
            effect(move || r.borrow_mut().push(format!("{key}s{}", map.signal(&key).is_some())));
        }
        let r = reads.clone();
        effect(move || r.borrow_mut().push(format!("len{}", map.len())));
    });
    took();
    map.insert(1, 10);
    assert_eq!(took(), ["1=Some(10)", "1?true", "1strue", "len1"]);
    map.insert(3, 30);
    assert_eq!(took(), ["len2"], "nobody asked about 3");
    map.insert(1, 11);
    map.update(&1, |v| *v += 1);
    assert_eq!(took(), ["1=Some(11)", "1=Some(12)"], "a value isn't whether it exists");
    map.remove(&3);
    assert_eq!(took(), ["len1"]);
    map.remove(&1);
    assert_eq!(took(), ["1=None", "1?false", "1sfalse", "len0"]);
    batch(|| {
        map.insert(1, 1);
        map.remove(&1);
        map.insert(1, 2);
    });
    assert_eq!(took(), ["1=Some(2)", "1?true", "1strue", "len1"]);
    batch(|| {
        map.remove(&1);
        map.insert(1, 3);
    });
    assert!(took().contains(&"1=Some(3)".to_string()), "replaced within one batch");
    map.insert(2, 2);
    took();
    map.retain(|k, _| *k == 1);
    assert!(took().contains(&"2=None".to_string()));
    assert_eq!(map.keys(), [1]);
    map.clear();
    assert_eq!(took(), ["1=None", "1?false", "1sfalse", "len0"]);
}

#[test]
fn asking_a_map_for_many_missing_keys_does_not_fill_memory() {
    let (_root, map) = Root::new(signal_map::<u32, u32>);
    let before = live_nodes();
    for key in 0..10_000 {
        let (_root, ()) = Root::new(|| {
            effect(move || _ = map.get(&key));
        });
    }
    assert!(live_nodes() < before + 200, "{} nodes left", live_nodes() - before);
    for key in 0..10_000 {
        map.get(&key);
    }
    assert!(live_nodes() < before + 200, "nothing is kept for a read that tracks nothing");
}

#[test]
fn a_cleanup_that_writes_what_its_effect_read_does_not_run_it_again() {
    let before = live_nodes();
    let runs = Rc::new(Cell::new(0));
    let (root, s) = Root::new(|| {
        let s = signal(0);
        let runs = runs.clone();
        effect(move || {
            s.get();
            signal(());
            runs.set(runs.get() + 1);
            on_cleanup(move || s.update(|v| *v += 10));
        });
        s
    });
    s.set(1);
    assert_eq!(runs.get(), 2, "once for the change");
    drop(root);
    assert_eq!(runs.get(), 2, "not while it ends");
    assert_eq!(live_nodes(), before);
}

/// An effect that holds a row's signal runs after the batch that removed the
/// row, and may still read it then.
#[test]
fn a_row_removed_in_a_batch_can_be_read_until_it_ends() {
    let (_root, (map, runs)) = Root::new(|| {
        let map: SignalMap<u32, u32> = signal_map();
        map.insert(1, 10);
        let runs = signal(0);
        let row = map.signal(&1).unwrap();
        effect(move || {
            row.get();
            untrack(|| runs.update(|r| *r += 1));
        });
        (map, runs)
    });
    batch(|| {
        map.update(&1, |v| *v = 11);
        map.remove(&1);
    });
    assert_eq!(runs.get(), 2);
    assert!(map.is_empty());
}

#[test]
fn writing_a_map_that_is_gone_does_nothing() {
    let (root, map) = Root::new(|| SignalMap::from_iter_untracked([(1, 'a')]));
    drop(root);
    assert!(!map.insert(2, 'b'));
    assert!(!map.update(&1, |v| *v = 'c'));
    map.upsert(1, || 'd', |_| ());
    assert!(!map.remove(&1));
    map.clear();
    map.retain(|_, _| false);
}

#[test]
fn a_memo_that_panics_makes_its_render_run_again() {
    let (_root, _) = Root::new(|| {
        let items = signal(vec![7]);
        let first = derived(move || items.with(|i| i[0]));
        let (asked, bump) = counter();
        let observer = Observer::new(bump);
        observer.track(|| assert_eq!(first.get(), 7));
        items.set(vec![]); // the writer has nothing to do with it
        assert_eq!(asked.get(), 1);
        assert!(!panic_of(|| observer.track(|| _ = first.get())).is_empty());
        items.set(vec![8]);
        assert_eq!(asked.get(), 2, "and again once it can work");
        observer.track(|| assert_eq!(first.get(), 8));
    });
}

#[test]
fn writing_what_a_memo_reads_inside_its_with_says_so() {
    let (_root, _) = Root::new(|| {
        let n = signal(1);
        let double = derived(move || n.get() * 2);
        effect(move || _ = double.get());
        let said = panic_of(|| double.with(|_| n.set(2)));
        assert!(said.contains("inside that memo's own `with`") && said.contains("tests.rs"), "{said}");
    });
}
