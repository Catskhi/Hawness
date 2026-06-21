mod event;
mod store;

pub use event::{Event, EventKind, NewEvent, SearchHit};
pub use store::EventStore;
