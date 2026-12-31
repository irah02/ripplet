//! Randomised checks of the reactive core against a from-scratch reference.
//!
//! Each case builds a random graph: signals, memos summing random earlier
//! nodes or reading one or another of them depending on a third, and effects
//! observing random nodes. It then applies random writes,
//! single or batched, and checks after every step that:
//! - every memo equals the value recomputed from the signals;
//! - every effect saw the current value, ran at most once per step, and ran
//!   if and only if the value it observes changed (no glitches, no misses);
//! - disposing the root frees every node it created.
//!
//! The generator is a seeded xorshift; a failure prints its seed, and
//! `RIPPLET_FUZZ_SEED=<seed>` reruns just that case.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use ripplet_reactive::{Memo, Root, Signal, batch, derived, effect, live_nodes, signal};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[derive(Clone, Copy)]
enum Node {
    Signal(Signal<i64>),
    Memo(Memo<i64>),
}

impl Node {
    fn get(self) -> i64 {
        match self {
            Node::Signal(s) => s.get(),
            Node::Memo(m) => m.get(),
        }
    }
}

/// How node `i` is computed: a signal, or a memo summing `inputs` (plus a
/// constant, so different memos differ), clamped so equal results happen
/// often and the memo's equality check gets exercised.
enum Spec {
    Signal,
    Memo {
        inputs: Vec<usize>,
        offset: i64,
    },
    /// Reads `yes` or `no`, whichever `which` says: what it depends on changes.
    Choice {
        which: usize,
        yes: usize,
        no: usize,
    },
}

fn reference(specs: &[Spec], signals: &[i64]) -> Vec<i64> {
    let mut values = Vec::with_capacity(specs.len());
    let mut next_signal = 0;
    for spec in specs {
        let v = match spec {
            Spec::Signal => {
                next_signal += 1;
                signals[next_signal - 1]
            }
            Spec::Memo { inputs, offset } => clamp(inputs.iter().map(|&i| values[i]).sum::<i64>() + offset),
            Spec::Choice { which, yes, no } => values[if values[*which] > 0 { *yes } else { *no }],
        };
        values.push(v);
    }
    values
}

fn clamp(v: i64) -> i64 {
    v.clamp(-3, 3)
}

struct Watcher {
    node: usize,
    runs: Rc<Cell<usize>>,
    seen: Rc<Cell<i64>>,
}

fn run_case(seed: u64) {
    let mut rng = Rng(seed.max(1));
    let before = live_nodes();
    let n_signals = 1 + rng.below(5);
    let n_memos = rng.below(12);
    let mut specs: Vec<Spec> = Vec::new();
    for _ in 0..n_signals {
        specs.push(Spec::Signal);
    }
    for _ in 0..n_memos {
        if rng.below(3) == 0 {
            let [which, yes, no] = [0; 3].map(|_| rng.below(specs.len()));
            specs.push(Spec::Choice { which, yes, no });
            continue;
        }
        let k = 1 + rng.below(3);
        let inputs = (0..k).map(|_| rng.below(specs.len())).collect();
        specs.push(Spec::Memo { inputs, offset: rng.below(3) as i64 - 1 });
    }
    // Shuffle nothing: inputs always point to earlier nodes, so it's a DAG.

    let mut signal_values: Vec<i64> = (0..n_signals).map(|_| rng.below(5) as i64 - 2).collect();
    let (root, (nodes, signals, watchers)) = Root::new(|| {
        let mut nodes: Vec<Node> = Vec::new();
        let mut signals: Vec<Signal<i64>> = Vec::new();
        for spec in &specs {
            let node = match spec {
                Spec::Signal => {
                    let s = signal(signal_values[signals.len()]);
                    signals.push(s);
                    Node::Signal(s)
                }
                Spec::Choice { which, yes, no } => {
                    let [which, yes, no] = [which, yes, no].map(|i| nodes[*i]);
                    Node::Memo(derived(move || if which.get() > 0 { yes.get() } else { no.get() }))
                }
                Spec::Memo { inputs, offset } => {
                    let inputs: Vec<Node> = inputs.iter().map(|&i| nodes[i]).collect();
                    let offset = *offset;
                    Node::Memo(derived(move || clamp(inputs.iter().map(|n| n.get()).sum::<i64>() + offset)))
                }
            };
            nodes.push(node);
        }
        let watchers: Vec<Watcher> = (0..1 + rng.below(4))
            .map(|_| {
                let node = rng.below(nodes.len());
                let (runs, seen) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(i64::MIN)));
                let (r, s, n) = (runs.clone(), seen.clone(), nodes[node]);
                effect(move || {
                    s.set(n.get());
                    r.set(r.get() + 1);
                });
                Watcher { node, runs, seen }
            })
            .collect();
        (nodes, signals, watchers)
    });

    let check = |step: &str, expected: &[i64], previous: &[i64], runs_before: &[usize]| {
        for (i, node) in nodes.iter().enumerate() {
            let got = ripplet_reactive::untrack(|| node.get());
            assert_eq!(got, expected[i], "seed {seed}, {step}: node {i}");
        }
        for (w, &before) in watchers.iter().zip(runs_before) {
            let ran = w.runs.get() - before;
            let changed = expected[w.node] != previous[w.node];
            assert!(ran <= 1, "seed {seed}, {step}: effect on node {} ran {ran} times", w.node);
            if changed {
                assert_eq!(ran, 1, "seed {seed}, {step}: effect on node {} missed a change", w.node);
            }
            if matches!(nodes[w.node], Node::Memo(_)) && !changed {
                assert_eq!(ran, 0, "seed {seed}, {step}: memo {} unchanged but its effect re-ran", w.node);
            }
            assert_eq!(
                w.seen.get(),
                expected[w.node],
                "seed {seed}, {step}: effect on node {} is stale",
                w.node
            );
        }
    };

    let mut expected = reference(&specs, &signal_values);
    // Effects run once when created; count from there.
    for w in &watchers {
        assert_eq!(w.runs.get(), 1, "seed {seed}: effect ran {} times on creation", w.runs.get());
    }
    let created: Vec<usize> = watchers.iter().map(|w| w.runs.get()).collect();
    check("initial", &expected, &expected, &created);
    for step in 0..30 {
        let previous = expected.clone();
        let runs_before: Vec<usize> = watchers.iter().map(|w| w.runs.get()).collect();
        let writes: Vec<(usize, i64)> =
            (0..1 + rng.below(3)).map(|_| (rng.below(n_signals), rng.below(5) as i64 - 2)).collect();
        let batched = writes.len() > 1 && rng.below(2) == 0;
        if batched {
            batch(|| {
                for &(i, v) in &writes {
                    signals[i].set(v);
                }
            });
            for &(i, v) in &writes {
                signal_values[i] = v;
            }
            expected = reference(&specs, &signal_values);
            check(&format!("step {step} (batched {writes:?})"), &expected, &previous, &runs_before);
        } else {
            // Unbatched: check after each write.
            let mut prev = previous;
            let mut runs = runs_before;
            for &(i, v) in &writes {
                signals[i].set(v);
                signal_values[i] = v;
                expected = reference(&specs, &signal_values);
                check(&format!("step {step} (write {i}={v})"), &expected, &prev, &runs);
                prev = expected.clone();
                runs = watchers.iter().map(|w| w.runs.get()).collect();
            }
        }
    }

    drop(root);
    assert_eq!(live_nodes(), before, "seed {seed}: disposing the root leaked nodes");
}

#[test]
fn random_graphs_match_the_reference() {
    if let Ok(seed) = std::env::var("RIPPLET_FUZZ_SEED") {
        return run_case(seed.parse().expect("RIPPLET_FUZZ_SEED is a number"));
    }
    for seed in 1..=500u64 {
        run_case(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    }
}

#[test]
fn nested_roots_and_cleanups_leave_no_nodes_behind() {
    let before = live_nodes();
    let cleaned = Rc::new(Cell::new(0));
    for round in 0..50 {
        let c = cleaned.clone();
        let (root, ()) = Root::new(move || {
            let s = signal(round);
            let children: Rc<RefCell<Vec<Root>>> = Rc::default();
            let kids = children.clone();
            effect(move || {
                let n = s.get();
                // Each run replaces the previous child scopes.
                kids.borrow_mut().clear();
                for i in 0..3 {
                    let c = c.clone();
                    let (child, ()) = Root::new(move || {
                        let m = derived(move || n + i);
                        effect(move || {
                            m.get();
                        });
                        ripplet_reactive::on_cleanup(move || c.set(c.get() + 1));
                    });
                    kids.borrow_mut().push(child);
                }
            });
            s.set(round + 1);
            ripplet_reactive::on_cleanup(move || children.borrow_mut().clear());
        });
        drop(root);
    }
    assert_eq!(live_nodes(), before, "nodes leaked");
    assert_eq!(cleaned.get(), 50 * 6, "every child cleanup ran exactly once");
}
