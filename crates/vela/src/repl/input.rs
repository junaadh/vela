//! Only stdin blocks on the reader thread. JavaScript stays on the runtime
//! thread, which either input or a host completion can unpark.
use super::editor::{read_char, stty};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;
use vela::{
    Error, Poll, RunError,
    diagnostic::Style,
    session::{AwaitStage, Session},
};

pub(super) struct Reader {
    request: Sender<()>,
    replies: Receiver<io::Result<String>>,
    reading: Cell<bool>,
    buffered: RefCell<VecDeque<String>>,
    running: Cell<bool>,
    style: Style,
}

impl Reader {
    pub fn new(tty: bool, style: Style) -> Self {
        let (request, requests) = mpsc::channel();
        let (send, replies) = mpsc::channel();
        let main = thread::current();
        thread::spawn(move || {
            while requests.recv().is_ok() {
                let result = if tty {
                    key()
                } else {
                    let mut line = String::new();
                    io::stdin().read_line(&mut line).map(|_| line)
                };
                if send.send(result).is_err() {
                    break;
                }
                main.unpark();
            }
        });
        Self {
            request,
            replies,
            reading: Cell::new(false),
            buffered: RefCell::default(),
            running: Cell::new(false),
            style,
        }
    }

    /// Only evaluation owns Ctrl-C. Preview inspection also enters the VM
    /// while editing, when the key belongs to the editor instead.
    pub fn run<T>(&self, f: impl FnOnce() -> T) -> T {
        self.running.set(true);
        let result = f();
        self.running.set(false);
        result
    }

    pub fn interrupted(&self) -> bool {
        self.running.get() && self.check_keys().unwrap_or(true)
    }

    fn request_key(&self) -> Result<(), Error> {
        if !self.reading.get() {
            self.request.send(())?;
            self.reading.set(true);
        }
        Ok(())
    }

    pub fn interrupt_await(&self, stage: AwaitStage) -> Result<bool, Error> {
        match stage {
            AwaitStage::Start => Ok(false),
            AwaitStage::Pending => self.check_keys(),
        }
    }

    // Keep the single outstanding read across evaluation and editing. While
    // the VM runs, save typeahead until the next prompt or discard it on ^C.
    fn check_keys(&self) -> Result<bool, Error> {
        self.request_key()?;
        while let Ok(reply) = self.replies.try_recv() {
            self.reading.set(false);
            let key = reply?;
            if key == "\x03" {
                self.buffered.borrow_mut().clear();
                return Ok(true);
            }
            self.buffered.borrow_mut().push_back(key);
            self.request_key()?;
        }
        Ok(false)
    }

    /// None means the editor needs to redraw after a background turn. Keep
    /// the same read in flight so the turn can't consume a keystroke.
    pub fn next(&self, session: &Session, rows: usize) -> Result<Option<String>, Error> {
        if let Some(key) = self.buffered.borrow_mut().pop_front() {
            return Ok(Some(key));
        }
        let fresh = !self.reading.get();
        self.request_key()?;
        let state = session.next_turn();
        // Give ready callbacks one turn between keys, but never let a
        // self-rescheduling immediate starve an already available key.
        if !fresh && let Ok(reply) = self.replies.try_recv() {
            self.reading.set(false);
            return Ok(Some(reply?));
        }
        match state {
            Poll::Idle => {
                self.reading.set(false);
                return Ok(Some(self.replies.recv()??));
            }
            Poll::Wait(deadline) if deadline.is_none_or(|at| at > Instant::now()) => {
                match deadline {
                    Some(at) => thread::park_timeout(at.saturating_duration_since(Instant::now())),
                    None => thread::park(),
                }
                if let Ok(reply) = self.replies.try_recv() {
                    self.reading.set(false);
                    return Ok(Some(reply?));
                }
            }
            Poll::Wait(_) | Poll::Ready => {}
        }
        if rows > 0 {
            let mut out = io::stdout().lock();
            write!(out, "\r\x1b[2K")?;
            for _ in 0..rows {
                write!(out, "\x1b[B\x1b[2K")?;
            }
            write!(out, "\x1b[{rows}A\r")?;
            out.flush()?;
        }
        if let Err(error) = self.run(|| session.poll_background()) {
            if matches!(error.downcast_ref::<RunError>().map(RunError::inner), Some(RunError::Interrupted)) {
                println!("^C");
                return Ok(None);
            }
            if error
                .downcast_ref::<RunError>()
                .and_then(RunError::exit_code)
                .is_some()
            {
                return Err(error);
            }
            eprintln!("{}", session.render(&error, self.style));
        }
        io::stdout().flush()?;
        Ok(None)
    }
}

// Read an escape sequence as one key. A lone Escape times out rather than
// suspending timers until the next keystroke.
fn key() -> io::Result<String> {
    let mut input = io::stdin().lock();
    let ch = read_char(&mut input)?;
    if ch != '\x1b' {
        return Ok(ch.to_string());
    }
    stty(&["min", "0", "time", "1"])?;
    let mut sequence = String::from(ch);
    let result = (|| -> io::Result<()> {
        let mut byte = [0];
        if input.read(&mut byte)? == 1 && matches!(byte[0], b'[' | b'O') {
            sequence.push(byte[0] as char);
            for _ in 0..16 {
                if input.read(&mut byte)? == 0 {
                    break;
                }
                sequence.push(byte[0] as char);
                if (b'@'..=b'~').contains(&byte[0]) {
                    break;
                }
            }
        }
        Ok(())
    })();
    stty(&["min", "1", "time", "0"])?;
    result?;
    Ok(sequence)
}
