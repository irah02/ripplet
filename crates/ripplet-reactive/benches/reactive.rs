//! Core operation costs. `cargo bench -p ripplet-reactive`.

use criterion::{BatchSize, Criterion, black_box, criterion_group, criterion_main};
use ripplet_reactive::{Root, batch, derived, effect, signal, signal_map};

fn create(c: &mut Criterion) {
    c.bench_function("create+dispose 1k signals", |b| {
        b.iter(|| {
            let (root, ()) = Root::new(|| {
                for i in 0..1000 {
                    black_box(signal(i));
                }
            });
            drop(root);
        })
    });
}

fn propagate(c: &mut Criterion) {
    let (_root, (source, _)) = Root::new(|| {
        let source = signal(0u64);
        let mut last = derived(move || source.get() + 1);
        for _ in 0..100 {
            let prev = last;
            last = derived(move || prev.get() + 1);
        }
        let sink = effect(move || {
            black_box(last.get());
        });
        (source, sink)
    });
    let mut n = 0;
    c.bench_function("set through a 100-memo chain", |b| {
        b.iter(|| {
            n += 1;
            source.set(n);
        })
    });

    let (_root, source) = Root::new(|| {
        let source = signal(0u64);
        for i in 0..1000 {
            effect(move || {
                black_box(source.get() + i);
            });
        }
        source
    });
    c.bench_function("set with 1k subscribed effects", |b| {
        b.iter(|| {
            n += 1;
            source.set(n);
        })
    });

    let (_root, signals) = Root::new(|| {
        let signals: Vec<_> = (0..100).map(|_| signal(0u64)).collect();
        let all = signals.clone();
        effect(move || {
            black_box(all.iter().map(|s| s.get()).sum::<u64>());
        });
        signals
    });
    c.bench_function("batch 100 writes into one effect", |b| {
        b.iter(|| {
            n += 1;
            batch(|| signals.iter().for_each(|s| s.set(n)));
        })
    });
}

fn maps(c: &mut Criterion) {
    c.bench_function("signal_map: insert 1k then update one", |b| {
        b.iter_batched(
            || (),
            |()| {
                let (root, ()) = Root::new(|| {
                    let map = signal_map::<u32, u32>();
                    for i in 0..1000 {
                        map.insert(i, i);
                    }
                    map.update(&500, |v| *v += 1);
                });
                drop(root);
            },
            BatchSize::SmallInput,
        )
    });
}

/// A list of 10,000 rows, each reading its own key.
fn map_rows(c: &mut Criterion) {
    const ROWS: u32 = 10_000;
    let (_root, map) = Root::new(|| {
        let map = signal_map::<u32, u32>();
        for i in 0..ROWS {
            map.insert(i, i);
            effect(move || {
                black_box(map.get(&i));
            });
        }
        map
    });
    c.bench_function("signal_map: add and remove a row among 10k", |b| {
        b.iter(|| {
            map.insert(ROWS, 0);
            map.remove(&ROWS);
        })
    });
}

criterion_group!(benches, create, propagate, maps, map_rows);
criterion_main!(benches);
