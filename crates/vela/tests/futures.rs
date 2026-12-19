//! Async host functions written as Rust futures: polled on the loop's thread, they
//! settle the promise their call returned.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;
use vela::{Rt, Value};

/// Ready once `duration` has passed: a thread sleeps, then wakes the task.
struct Sleep {
    state: Arc<Mutex<(bool, Option<Waker>)>>,
}

fn sleep(duration: Duration) -> Sleep {
    let state = Arc::new(Mutex::new((false, None::<Waker>)));
    let shared = state.clone();
    std::thread::spawn(move || {
        std::thread::sleep(duration);
        let mut state = shared.lock().unwrap();
        state.0 = true;
        if let Some(waker) = state.1.take() {
            waker.wake();
        }
    });
    Sleep { state }
}

impl Future for Sleep {
    type Output = ();
    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        let mut state = self.state.lock().unwrap();
        if state.0 {
            Poll::Ready(())
        } else {
            state.1 = Some(context.waker().clone());
            Poll::Pending
        }
    }
}

/// A value one host function sends and a future of another receives, on one thread.
#[derive(Default)]
struct Slot {
    value: Option<String>,
    waker: Option<Waker>,
}

struct Receive(Rc<RefCell<Slot>>);

impl Future for Receive {
    type Output = String;
    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<String> {
        let mut slot = self.0.borrow_mut();
        match slot.value.take() {
            Some(value) => Poll::Ready(value),
            None => {
                slot.waker = Some(context.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// Waits, then doubles.
#[vela::function]
async fn slow_double(value: f64, millis: u32) -> f64 {
    sleep(Duration::from_millis(millis.into())).await;
    value * 2.0
}

fn rt() -> Rt {
    let mut rt = Rt::new();
    let slot = Rc::new(RefCell::new(Slot::default()));
    let sender = slot.clone();
    rt.module("app")
        .async_function("ready", |value: f64| async move { value + 1.0 })
        .unwrap()
        .async_function("fail", |message: String| async move {
            Err::<f64, String>(message)
        })
        .unwrap()
        .async_function("receive", move || Receive(slot.clone()))
        .unwrap()
        .function("send", move |value: String| {
            let mut slot = sender.borrow_mut();
            slot.value = Some(value);
            if let Some(waker) = slot.waker.take() {
                waker.wake();
            }
        })
        .unwrap()
        .async_function("local", |count: u32| {
            // Not `Send`: futures stay on the loop's thread.
            let counter = Rc::new(RefCell::new(0));
            async move {
                for _ in 0..count {
                    sleep(Duration::from_millis(1)).await;
                    *counter.borrow_mut() += 1;
                }
                *counter.borrow()
            }
        })
        .unwrap()
        .functions(vela::functions![slow_double])
        .unwrap();
    rt
}

fn texts(items: &[&str]) -> Value {
    Value::Array(items.iter().map(|&item| Value::from(item)).collect())
}

#[test]
fn futures_settle_their_promises() {
    let source = r#"
        import { ready, fail, slowDouble, local } from "app";
        const out: string[] = [];
        async function main() {
            out.push(String(await ready(1)));
            try { await fail("no luck"); } catch (e) { out.push((e as Error).message); }
            const [a, b] = await Promise.all([slowDouble(2, 30), slowDouble(5, 10)]);
            out.push(String(a), String(b));
            out.push(String(await local(3)));
        }
        main();
        out;
    "#;
    assert_eq!(
        rt().run_source("main.ts", source).unwrap(),
        texts(&["2", "no luck", "4", "10", "3"])
    );
}

#[test]
fn futures_and_javascript_take_turns() {
    let source = r#"
        import { receive, send, slowDouble } from "app";
        const out: string[] = [];
        receive().then((v: string) => out.push("received " + v));
        setTimeout(() => { out.push("timer"); send("hello"); }, 5);
        slowDouble(1, 40).then((v: number) => out.push("slow " + v));
        out.push("sync");
        out;
    "#;
    assert_eq!(
        rt().run_source("main.ts", source).unwrap(),
        texts(&["sync", "timer", "received hello", "slow 2"])
    );
}

#[test]
fn async_functions_are_declared_as_promises() {
    let declaration = rt().declaration("app").unwrap();
    for expected in [
        "(arg0: number): Promise<number>;",
        "/** Waits, then doubles. */",
        "(value: number, millis: number): Promise<number>;",
        "(): Promise<string>;",
    ] {
        assert!(
            declaration.contains(expected),
            "{expected} in:\n{declaration}"
        );
    }
}

/// Never ready; counts its drops.
struct Forever(Rc<RefCell<u32>>);

impl Future for Forever {
    type Output = f64;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<f64> {
        Poll::Pending
    }
}

impl Drop for Forever {
    fn drop(&mut self) {
        *self.0.borrow_mut() += 1;
    }
}

#[test]
fn a_new_run_drops_the_futures_of_the_last() {
    let mut rt = rt();
    let drops = Rc::new(RefCell::new(0));
    let counter = drops.clone();
    // Interrupted before the call, the run would leave no future to drop.
    static CALLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    rt.module("forever")
        .async_function("forever", move || {
            CALLED.store(true, std::sync::atomic::Ordering::Relaxed);
            Forever(counter.clone())
        })
        .unwrap();
    let source = r#"import { forever } from "forever"; forever(); 1;"#;
    // A run clears interrupts asked for before it started, so ask until it ends.
    let done = std::sync::atomic::AtomicBool::new(false);
    let outcome = std::thread::scope(|scope| {
        let interrupter = rt.interrupter();
        let done = &done;
        scope.spawn(move || {
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(10));
                if CALLED.load(std::sync::atomic::Ordering::Relaxed) {
                    interrupter.interrupt();
                }
            }
        });
        let outcome = rt.run_source("main.ts", source);
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        outcome
    });
    let message = outcome.unwrap_err().to_string();
    assert!(message.contains("interrupt"), "{message}");
    assert_eq!(*drops.borrow(), 0);
    let source = r#"import { ready } from "app"; ready(1).then((v: number) => v);"#;
    assert!(rt.run_source("main.ts", source).is_ok());
    assert_eq!(*drops.borrow(), 1);
}
