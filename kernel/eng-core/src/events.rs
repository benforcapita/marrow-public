use std::any::{TypeId, type_name};
use std::panic::Location;
use std::slice::Iter;

use crate::Entity;

/// A fact that a brick or an entity announces. Nobody can change it afterwards.
///
/// Bricks and entities meet only here. A brick announces that something
/// happened; an entity that subscribed decides what that means for itself.
/// Define one with [`event!`](crate::event); a brick exports with `publish!`.
///
/// ```
/// use eng_core::event;
/// event!(Hit for enemy { enemy: eng_core::Entity, damage: i64 });
/// ```
///
/// Writing the impl by hand does not compile; the macro is the only door:
///
/// ```compile_fail,E0277
/// use eng_core::Event;
/// struct Custom;
/// impl Event for Custom {}
/// ```
pub trait Event: Sealed + Send + Sync + 'static {
    /// Whether a brick exports it, so it means nothing without that brick. Events that
    /// a game defines for its own entities leave this alone.
    const EXPORTED: bool = false;

    /// The one entity this is for. `None` reaches every entity that subscribed.
    fn target(&self) -> Option<Entity> {
        None
    }
}

/// What an event field can hold: a plain value that travels whole. Nothing
/// shared, nothing mutable, so two holders can never change the same thing and
/// replay needs nothing but the events.
///
/// Sealed to these types: `bool`, `i64`, `u64`, `f32`, `String` and `Entity`.
/// A field of any other type does not compile:
///
/// ```compile_fail,E0277
/// use eng_core::event;
/// use std::sync::{Arc, Mutex};
/// event!(Shared { cell: Arc<Mutex<i64>> });
/// ```
///
/// Neither does a newtype that wraps one:
///
/// ```compile_fail,E0277
/// use eng_core::{Value, event};
/// use std::sync::{Arc, Mutex};
/// struct Cell(Arc<Mutex<u64>>);
/// impl Value for Cell {}
/// event!(Leak { cell: Cell });
/// ```
pub trait Value: Sealed + Send + Sync + 'static {}

macro_rules! plain_values {
    ($($type:ty),*) => {
        $(impl Sealed for $type {}
        impl Value for $type {})*
    };
}
plain_values!(bool, i64, u64, f32, String, Entity);

/// Keeps `Event` implementable only through `event!` and `publish!`. Both macros
/// expand downstream, so the seal is technically public; a project lint rejects
/// any impl written by hand. Never implement it directly.
#[doc(hidden)]
pub trait Sealed {}

/// Defines an event whose fields are plain values. With `for`, only the entity
/// in that field gets the event; otherwise every subscriber does. Attributes
/// such as `#[derive(...)]` pass through to the struct.
///
/// ```
/// use eng_core::{Entity, Event, event};
/// event!(Fell {});
/// event!(#[derive(Clone, Copy, Debug, PartialEq)] Hit for enemy { enemy: Entity, damage: i64 });
/// fn aimed(hit: &Hit) -> Option<Entity> {
///     hit.target()
/// }
/// ```
///
/// A field that is not a plain value does not compile:
///
/// ```compile_fail,E0277
/// use eng_core::event;
/// struct NotPlain;
/// event!(Bad { field: NotPlain });
/// ```
#[macro_export]
macro_rules! event {
    ($(#[$meta:meta])* $event:ident $(for $target:ident)? { $($field:ident: $type:ty),* $(,)? }) => {
        $(#[$meta])*
        pub struct $event {
            $(pub $field: $type,)*
        }
        impl $crate::Sealed for $event {}
        impl $crate::Event for $event {
            $(fn target(&self) -> Option<$crate::Entity> {
                Some(self.$target)
            })?
        }
        const _: () = {
            fn plain<T: $crate::Value>() {}
            $(let _ = plain::<$type>;)*
        };
    };
}

/// Tells one type of event from another without knowing either.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EventType {
    id: TypeId,
    name: &'static str,
    exported: bool,
}

impl EventType {
    pub fn of<E: Event>() -> Self {
        Self {
            id: TypeId::of::<E>(),
            name: type_name::<E>(),
            exported: E::EXPORTED,
        }
    }

    pub fn exported(&self) -> bool {
        self.exported
    }

    /// The Rust path of the type, for messages.
    pub fn name(&self) -> &'static str {
        self.name
    }
}

/// Events of one type sent during the previous tick, in the order they were sent.
/// Every phase of a tick reads the same ones, and a draw system reads that same
/// batch: the latest tick, however often the host draws. A tick nobody draws is
/// never seen in `draw`, and drawing twice in one tick shows the batch twice —
/// a one-off effect such as a sound cannot key off `draw`.
pub struct Reader<'a, T>(pub(crate) &'a [T]);

impl<'a, T> Reader<'a, T> {
    pub fn read(&self) -> &'a [T] {
        self.0
    }
}

impl<'a, T> IntoIterator for Reader<'a, T> {
    type Item = &'a T;
    type IntoIter = Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// An event with the file and line of its `send`, so an error can point there
/// even after the event travels through a type-erased queue.
pub(crate) type Stamped<T> = (T, &'static Location<'static>);

/// Sends events that arrive on the next tick, never on this one.
pub struct Writer<'a, T>(pub(crate) &'a mut Vec<Stamped<T>>);

impl<T> Writer<'_, T> {
    #[track_caller]
    pub fn send(&mut self, event: T) {
        self.0.push((event, Location::caller()));
    }
}
