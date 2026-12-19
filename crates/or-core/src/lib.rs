//! Pure domain logic for OR Start List.
//!
//! Nothing in this crate touches the disk, the network, the clock or a thread.
//! Everything is a function of its inputs, so it can be tested exhaustively.

pub mod change;
pub mod domain;
pub mod draft;
pub mod event;
pub mod model;
pub mod money;
pub mod rules;
pub mod text;

pub use change::{Change, Key, Row, project};
pub use domain::*;
pub use draft::{CourseChoice, Draft, DraftView, Problem};
pub use event::{Envelope, LocalEvent};
pub use model::{CompetitorIdx, Filter, Hits, Jump, JumpIndex, JumpLetter, Model, RowView, SEARCH_LIMIT};
pub use money::{MoneyError, format_euros, parse_euros};
pub use rules::{Payer, Quote};
