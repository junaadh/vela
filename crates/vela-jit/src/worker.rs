//! The thread that compiles functions while the program goes on.

use crate::{Codegen, Processor};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use vela_vm::tier::{Asked, Region};

type Made = (Asked, Region, Option<Vec<u8>>);

/// How many are put where they can run at once: each time costs the program a little.
const MANY: usize = 32;

pub(crate) struct Worker {
    asks: Sender<(Asked, Region)>,
    gives: Receiver<Made>,
    /// What functions share, given before the first of them.
    stubs: Receiver<Option<Vec<u8>>>,
    /// How many it was asked for and has not given.
    waiting: usize,
    made: Vec<Made>,
}

impl Worker {
    /// `None` when there can be no thread. It ends when this is dropped.
    pub(crate) fn new() -> Option<Self> {
        let (asks, asked) = channel::<(Asked, Region)>();
        let (give, gives) = channel();
        let (give_stubs, stubs) = channel();
        let work = move || {
            let mut codegen = Codegen::new(Processor::This);
            // Nobody waits for them when the program is over by now.
            let _ = give_stubs.send(codegen.as_mut().and_then(Codegen::stubs));
            // Asked again, there are none.
            drop(give_stubs);
            for (asked, region) in asked {
                let code = codegen.as_mut().and_then(|codegen| codegen.compile(&region, None));
                if give.send((asked, region, code)).is_err() {
                    return;
                }
            }
        };
        std::thread::Builder::new().name("vela-jit".into()).spawn(work).ok()?;
        Some(Self { asks, gives, stubs, waiting: 0, made: Vec::new() })
    }

    pub(crate) fn ask(&mut self, asked: Asked, region: Region) {
        if self.asks.send((asked, region)).is_ok() {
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
