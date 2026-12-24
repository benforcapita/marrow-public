//! The log that every test brick and entity writes to.
//!
//! It lives outside the kernel, so a broken kernel cannot hide a mistake from the
//! checker. It is not game memory: bricks and entities only write to it, and nothing
//! in the game reads it back except the checker.

use std::sync::{Mutex, MutexGuard, PoisonError};

use eng_core::{Entity, Tick};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Event {
    /// Asks the runtime for an entity.
    Order,
    Hit,
    Hurt,
    Died,
    Mark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum What {
    Sent(Event),
    /// An entity reacted to it.
    Handled(Event),
    /// An entity asked to leave.
    Left,
    Score(u64),
    /// The checker looked at this tick.
    Checked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    pub tick: u64,
    pub who: &'static str,
    pub what: What,
    /// The entity it is about, if there is one.
    pub entity: Option<Entity>,
}

/// One drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub tick: u64,
    pub line: String,
    pub marks: usize,
}

#[derive(Default)]
struct Notes {
    records: Vec<Record>,
    pictures: Vec<Picture>,
}

/// Leaked and shared by reference, because a brick can hold only fixed `Copy` constants.
#[derive(Clone, Copy)]
pub struct Environment(&'static Mutex<Notes>);

impl Default for Environment {
    fn default() -> Self {
        Self(Box::leak(Box::default()))
    }
}

impl Environment {
    fn open(&self) -> MutexGuard<'_, Notes> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn note(&self, tick: Tick, who: &'static str, what: What, entity: Option<Entity>) {
        self.open().records.push(Record {
            tick: tick.0,
            who,
            what,
            entity,
        });
    }

    pub fn records(&self) -> Vec<Record> {
        self.open().records.clone()
    }

    pub fn show(&self, picture: Picture) {
        self.open().pictures.push(picture);
    }

    pub fn pictures(&self) -> Vec<Picture> {
        self.open().pictures.clone()
    }
}
