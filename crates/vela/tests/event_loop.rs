//! The embedding API's event loop: `Rt::start`, `Run::poll` and `Run::run_until_idle`,
//! async host functions settled through a `Resolver` (now, later, or on the worker
//! pool), and `Interrupter`.

use std::time::{Duration, Instant};
use vela::{Poll, Resolver, Rt, Value};

fn runtime() -> Rt {
    let mut rt = Rt::new();
    let mut host = rt.module("host");
    host.async_function("now", |text: &str, resolver: Resolver<String>| {
        resolver.resolve(format!("now {text}"))
    })
    .unwrap();
    host.async_function("pool", |text: &str, resolver: Resolver<String>| {
        let text = text.to_string();
        resolver.spawn_blocking(move || {
            std::thread::sleep(Duration::from_millis(20));
            Ok::<_, String>(format!("pool {text}"))
        })
    })
    .unwrap();
    host.async_function("fail", |text: &str, resolver: Resolver<String>| {
        resolver.reject(format!("failed {text}"))
    })
    .unwrap();
    host.async_function("drop", |_: &str, _resolver: Resolver<String>| {})
        .unwrap();
    rt
}

fn run(source: &str) -> Result<Value, vela::Error> {
    runtime().run_source("main.ts", source)
}

#[test]
fn async_host_functions_settle_their_promises() {
    let source = r#"
        import { now, pool, fail, drop } from "host";
        const out: string[] = [];
        (async () => {
          out.push(await now("a"));
          out.push(await pool("b"));
          try { await fail("c"); } catch (e) { out.push((e as Error).message); }
          try { await drop("d"); } catch (e) { out.push((e as Error).message); }
          const all = await Promise.all([pool("x"), pool("y"), now("z")]);
          out.push(all.join(" "));
        })();
        out;
    "#;
    assert_eq!(
        run(source).unwrap(),
        Value::Array(
            [
                "now a",
                "pool b",
                "failed c",
                "the host dropped the promise's resolver without settling it",
                "pool x pool y now z",
            ]
            .map(Value::from)
            .into()
        )
    );
}

#[test]
fn host_promises_and_timers_interleave_in_node_order() {
    let source = r#"
        import { pool } from "host";
        const out: string[] = [];
        pool("p").then((v) => {
          out.push(v);
          setImmediate(() => out.push("immediate after the poll phase"));
          setTimeout(() => out.push("timer after"), 0);
        });
        setTimeout(() => out.push("timer first"), 1);
        out;
    "#;
    assert_eq!(
        run(source).unwrap(),
        Value::Array(
            [
                "timer first",
                "pool p",
                "immediate after the poll phase",
                "timer after"
            ]
            .map(Value::from)
            .into()
        )
    );
}

#[test]
fn poll_runs_turns_without_sleeping() {
    let rt = runtime();
    let program = rt
        .load_source(
            "main.ts",
            r#"
            import { pool } from "host";
            const out: string[] = [];
            setTimeout(() => out.push("timer"), 30);
            pool("job").then((v) => out.push(v));
            out;
            "#,
        )
        .unwrap();
    let mut run = rt.start(&program).unwrap();
    let mut waits = 0;
    loop {
        let state = run.poll().unwrap();
        // The host runs the pool's tasks itself.
        for job in run.take_jobs() {
            std::thread::scope(|scope| {
                scope.spawn(move || job.run());
            });
        }
        match state {
            Poll::Idle => break,
            Poll::Ready => {}
            Poll::Wait(deadline) => {
                waits += 1;
                let deadline = deadline.expect("a timer is scheduled");
                std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
            }
        }
    }
    assert!(waits > 0);
    assert_eq!(
        run.result().unwrap(),
        Value::Array(["pool job", "timer"].map(Value::from).into())
    );
}

#[test]
fn interrupt_stops_running_code_and_a_waiting_loop() {
    for source in ["for (;;) {}", "setTimeout(() => {}, 60_000);"] {
        let mut rt = runtime();
        rt.set_limits(vela::Limits {
            steps: u64::MAX,
            ..vela::Limits::default()
        });
        let program = rt.load_source("main.ts", source).unwrap();
        let stop = rt.interrupter();
        let started = Instant::now();
        let error = std::thread::scope(|scope| {
            scope.spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                stop.interrupt();
            });
            let mut run = rt.start(&program)?;
            run.run_until_idle()
        })
        .unwrap_err();
        assert!(
            error.to_string().contains("interrupted"),
            "{source}: {error}"
        );
        assert!(started.elapsed() < Duration::from_secs(5), "{source}");
    }
}

#[test]
fn the_step_budget_covers_the_whole_run() {
    let mut rt = runtime();
    rt.set_limits(vela::Limits {
        steps: 100_000,
        ..vela::Limits::default()
    });
    let error = rt
        .run_source("main.ts", "let n = 0; const t = setInterval(() => { for (let i = 0; i < 1000; i++) n++; }, 0); n;")
        .unwrap_err();
    assert!(error.to_string().contains("step limit"), "{error}");
}
