//! Explicit actors for attributable domain actions.

use crate::UserId;

/// An actor that caused a domain action.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Actor {
    /// A human user authenticated by their immutable internal identity.
    User(UserId),
    /// A trusted named system actor.
    System(SystemActor),
}

/// Named trusted system actors available at the current architecture stage.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SystemActor {
    /// The Manager modular monolith.
    Manager,
}
