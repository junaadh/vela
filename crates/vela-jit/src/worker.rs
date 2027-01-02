//! The thread that compiles functions while the program goes on.

use crate::again::{Kept, lasting};
use crate::{Codegen, Processor};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use vela_vm::tier::{Asked, Region};

type Made = (Asked, Region, Option<Vec<u8>>);

/// What the thread is asked.
pub(crate) enum Ask {
    Make(Box<(Asked, Region)>),
    /// To keep this code, by its [crate::name_of], for another run.
    Keep([u8; 16], Vec<u8>),
    /// To write what it keeps. Who waits for that is told.
    Save(Option<Sender<()>>),
}

/// How many are put where they can run at once: each time costs the program a little.
const MANY: usize = 32;

pub(crate) struct Worker {
    asks: Sender<Ask>,
    gives: Receiver<Made>,
    /// What functions share, given before the first of them.
    stubs: Receiver<Option<Vec<u8>>>,
    /// How many it was asked for and has not given.
    waiting: usize,
    made: Vec<Made>,
}

impl Worker {
    /// `None` when there can be no thread. It ends when this is dropped, and `kept`, where what it
    /// makes is kept for another run.
    pub(crate) fn new(kept: Option<&Kept>) -> Option<Self> {
        let (asks, asked) = channel::<Ask>();
        let (give, gives) = channel();
        let (give_stubs, stubs) = channel();
        let (mut keeps, over) = kept.map(|kept| kept.keeps(asks.clone())).unzip();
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
                    Ask::Make(_) if over.as_ref().is_some_and(|over| over.load(Ordering::Relaxed)) => {}
                    Ask::Make(one) => {
                        let (asked, region) = *one;
                        let code = codegen.as_mut().and_then(|codegen| codegen.compile(&region, None));
                        if let (Some(keeps), Some(code)) = (&mut keeps, &code)
                            && let Some(name) = lasting(&region)
                        {
                            keeps.add(name, code.clone());
                        }
                        if give.send((asked, region, code)).is_err() {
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
        Some(Self { asks, gives, stubs, waiting: 0, made: Vec::new() })
    }

    pub(crate) fn ask(&mut self, asked: Asked, region: Region) {
        if self.asks.send(Ask::Make(Box::new((asked, region)))).is_ok() {
            self.waiting += 1;
        }
    }

    /// What functions share, once.
    pub(crate) fn stubs(&self) -> Option<Vec<u8>> {
        self.stubs.recv().ok()?
    }

    /// Those that are made, when they are many or all there are.
    pub(crate) fn made(&mut self) -> Option<Vec<Made>> {
        loop {
            match self.gives.try_recv() {
                Ok(made) => {
                    self.waiting -= 1;
                    self.made.push(made);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.waiting = 0;
                    break;
                }
            }
        }
        let give = !self.made.is_empty() && (self.waiting == 0 || self.made.len() >= MANY);
        give.then(|| std::mem::take(&mut self.made))
    }
}
