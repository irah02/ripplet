//! `channel`, `listen` and `spawn_tokio`: data from other threads into signals.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{exists, mount, settle};

type Slot<T> = Rc<Cell<Option<T>>>;

#[gpui::test]
fn messages_from_another_thread_land_in_one_batch(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let renders = Rc::new(Cell::new(0u32));
    let slot: Slot<Sender<u32>> = Rc::default();
    let (r, s) = (renders.clone(), slot.clone());
    let cx = mount(cx, move || {
        component(move || {
            let total = signal(0u32);
            let inbox = channel(move |n: u32| total.update(|t| *t += n));
            s.set(Some(inbox));
            let r = r.clone();
            move |_, _| {
                r.set(r.get() + 1);
                let label = format!("total-{}", total.get());
                div().size(px(10.)).debug_selector(move || label.clone())
            }
        })
    });
    let before = renders.get();
    let inbox = slot.take().unwrap();
    std::thread::spawn(move || {
        for _ in 0..1000 {
            inbox.send(1);
        }
    })
    .join()
    .unwrap();
    assert!(exists(cx, "total-1000"));
    assert_eq!(renders.get() - before, 1, "a burst re-renders once");
}

#[gpui::test]
fn channel_closes_when_its_component_unmounts(cx: &mut TestAppContext) {
    let show: Slot<Signal<bool>> = Rc::default();
    let sender: Slot<Sender<()>> = Rc::default();
    let (sh, se) = (show.clone(), sender.clone());
    fn child(se: Slot<Sender<()>>) -> Component {
        component(move || {
            se.set(Some(channel(|_: ()| {})));
            |_, _| div()
        })
    }
    let cx = mount(cx, move || {
        component(move || {
            let visible = signal(true);
            sh.set(Some(visible));
            let se = se.clone();
            move |_, _| div().children(visible.get().then(|| child(se.clone())))
        })
    });
    let tx = sender.take().unwrap();
    assert!(tx.send(()));
    show.get().unwrap().set(false);
    settle(cx);
    assert!(tx.is_closed());
    assert!(!tx.send(()), "send reports the receiver is gone");
}

#[gpui::test]
fn listen_handles_a_stream(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        component(|| {
            let seen = signal(Vec::<u32>::new());
            listen(futures::stream::iter([1, 2, 3]), move |n| seen.update(|v| v.push(n)));
            move |_, _| {
                let label = format!("seen-{:?}", seen.get());
                div().size(px(10.)).debug_selector(move || label.clone())
            }
        })
    });
    assert!(exists(cx, "seen-[1, 2, 3]"));
}

#[gpui::test]
fn spawn_tokio_results_can_be_awaited_from_ui_code(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let cx = mount(cx, || {
        component(|| {
            let answer = signal(0u64);
            spawn_local(async move {
                let n = spawn_tokio(async {
                    // Needs a tokio runtime: tokio's own timer.
                    tokio_sleep().await;
                    42
                })
                .await;
                answer.set(n);
            })
            .detach();
            move |_, _| {
                let label = format!("answer-{}", answer.get());
                div().size(px(10.)).debug_selector(move || label.clone())
            }
        })
    });
    for _ in 0..100 {
        if exists(cx, "answer-42") {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
        settle(cx);
    }
    panic!("the tokio result never arrived");
}

async fn tokio_sleep() {
    // `tokio` is only a dependency of ripplet here; reach its timer through a
    // handle so the test needs no direct dependency.
    let (tx, rx) = futures::channel::oneshot::channel();
    ripplet::tokio_handle().spawn(async move {
        let _ = tx.send(());
    });
    let _ = rx.await;
}

#[test]
fn tokio_work_stops_when_nobody_waits_for_it() {
    struct Tell(std::sync::mpsc::Sender<()>);
    impl Drop for Tell {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }
    let (told, stopped) = std::sync::mpsc::channel();
    let tell = Tell(told);
    let work = spawn_tokio(async move {
        let _tell = tell;
        std::future::pending::<()>().await
    });
    drop(work);
    stopped.recv_timeout(Duration::from_secs(5)).expect("aborted");
}
