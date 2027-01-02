//! The threads that compile functions while the program goes on.

use crate::again::{Kept, lasting};
use crate::{Codegen, Processor};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use vela_vm::tier::{Asked, Region};

/// The thread that made it is the first.
type Made = (usize, Asked, Region, Option<Vec<u8>>);

/// What a thread is asked.
pub(crate) enum Ask {
    Make(Box<(Asked, Region)>),
    /// To keep this code, by its [crate::name_of], for another run: the first thread alone.
    Keep([u8; 16], Vec<u8>),
    /// To write what it keeps. Who waits for that is told.
    Save(Option<Sender<()>>),
}

/// How many are put where they can run at once: each time costs the program a little.
const MANY: usize = 32;
/// How many threads there are at most, and how many functions wait for one before there is another. A
/// program gets hot in many places at once, and is slow until they are made.
const THREADS: usize = 3;
const WAIT: usize = 4;

struct Thread {
    asks: Sender<Ask>,
    /// How many it was asked for and has not given, and how many steps those have: some take as long as a
    /// hundred others.
    waiting: usize,
    steps: usize,
}

pub(crate) struct Worker {
    threads: Vec<Thread>,
    /// How many there can be on this machine.
    most: usize,
    give: Sender<Made>,
    gives: Receiver<Made>,
    /// What functions share, given by the first thread before the first of them.
    stubs: Receiver<Option<Vec<u8>>>,
    made: Vec<Made>,
    /// Where the other threads have what they make kept, and whether the program is over.
    keeper: Option<(Sender<Ask>, Arc<AtomicBool>)>,
}

impl Worker {
    /// `None` when there can be no thread. They end when this is dropped, and `kept`, where what they
    /// make is kept for another run.
    pub(crate) fn new(kept: Option<&Kept>) -> Option<Self> {
        let (asks, asked) = channel::<Ask>();
        let (give, gives) = channel();
        let (give_stubs, stubs) = channel();
        let (mut keeps, over) = kept.map(|kept| kept.keeps(asks.clone())).unzip();
        let keeper = over.clone().map(|over| (asks.clone(), over));
        let gives_made = give.clone();
        let work = move || {
            let mut codegen = Codegen::new(Processor::This);
            let shared = codegen.as_mut().and_then(Codegen::stubs);
            // Nobody waits for them when the program is over by now.
            let _ = give_stubs.send(shared.clone());
            // Asked again, there are none.
            drop(give_stubs);
            for ask in asked {
                match ask {
                    // Nobody waits for these any more, and the program is to end.
                    Ask::Make(_) if is_over(over.as_ref()) => {}
                    Ask::Make(one) => {
                        let (made, name) = make(0, codegen.as_mut(), *one, keeps.is_some());
                        if let (Some(keeps), Some(name), Some(code)) = (&mut keeps, name, &made.3) {
                            keeps.add(name, code.clone());
                        }
                        if gives_made.send(made).is_err() {
                            return;
                        }
                    }
                    Ask::Keep(name, code) => {
                        if let Some(keeps) = &mut keeps {
                            keeps.add(name, code);
                        }
                    }
                    Ask::Save(waits) => {
                        // Who waited has ended the program when this cannot be said.
                        if waits.as_ref().is_none_or(|waits| waits.send(()).is_ok())
                            && let (Some(keeps), Some(shared)) = (&mut keeps, &shared)
                        {
                            keeps.save(waits.is_some(), shared);
                        }
                    }
                }
            }
        };
        std::thread::Builder::new().name("vela-jit".into()).spawn(work).ok()?;
        let most = std::thread::available_parallelism().map_or(1, |all| all.get() / 2).clamp(1, THREADS);
        Some(Self { threads: vec![Thread { asks, waiting: 0, steps: 0 }], most, give, gives, stubs, made: Vec::new(), keeper })
    }

    /// One more thread, which only compiles.
    fn add(&mut self) -> Option<()> {
        let (asks, asked) = channel::<Ask>();
        let (at, give, keeper) = (self.threads.len(), self.give.clone(), self.keeper.clone());
        let work = move || {
            let mut codegen = Codegen::new(Processor::This);
            for ask in asked {
                let Ask::Make(one) = ask else { continue };
                if is_over(keeper.as_ref().map(|(_, over)| over)) {
                    continue;
                }
                let (made, name) = make(at, codegen.as_mut(), *one, keeper.is_some());
                if let (Some((first, _)), Some(name), Some(code)) = (&keeper, name, &made.3) {
                    let _ = first.send(Ask::Keep(name, code.clone()));
                }
                if give.send(made).is_err() {
                    return;
                }
            }
        };
        std::thread::Builder::new().name("vela-jit".into()).spawn(work).ok()?;
        self.threads.push(Thread { asks, waiting: 0, steps: 0 });
        Some(())
    }

    pub(crate) fn ask(&mut self, asked: Asked, region: Region) {
        if self.threads.len() < self.most && self.threads.iter().all(|thread| thread.waiting >= WAIT) && self.add().is_none() {
            self.most = self.threads.len();
        }
        let Some(thread) = self.threads.iter_mut().min_by_key(|thread| thread.steps) else { return };
        let steps = region.steps.len();
        if thread.asks.send(Ask::Make(Box::new((asked, region)))).is_ok() {
            thread.waiting += 1;
            thread.steps += steps;
        }
    }

    /// What functions share, once.
    pub(crate) fn stubs(&self) -> Option<Vec<u8>> {
        self.stubs.recv().ok()?
    }

    /// Those that are made, when they are many or all there are.
    pub(crate) fn made(&mut self) -> Option<Vec<(Asked, Region, Option<Vec<u8>>)>> {
        loop {
            match self.gives.try_recv() {
                Ok(made) => {
                    let thread = &mut self.threads[made.0];
                    thread.waiting -= 1;
                    thread.steps -= made.2.steps.len();
                    self.made.push(made);
                }
                // This has a way to give itself, so it is never that all are gone.
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        let give = !self.made.is_empty() && (self.made.len() >= MANY || self.threads.iter().all(|thread| thread.waiting == 0));
        give.then(|| self.made.drain(..).map(|(_, asked, region, code)| (asked, region, code)).collect())
    }
}

fn is_over(over: Option<&Arc<AtomicBool>>) -> bool {
    over.is_some_and(|over| over.load(Ordering::Relaxed))
}

/// The code of a region, made by the thread `at`, and what another run finds it by, if it `keeps` that and one
/// can have it.
fn make(at: usize, codegen: Option<&mut Codegen>, (asked, region): (Asked, Region), keeps: bool) -> (Made, Option<[u8; 16]>) {
    let code = codegen.and_then(|codegen| codegen.compile(&region, None));
    let name = code.as_ref().filter(|_| keeps).and_then(|_| lasting(&region));
    ((at, asked, region, code), name)
}
