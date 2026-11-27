//! Compare a full build with a survival progress capture and compute what is
//! left to build.
//!
//! * [`find_alignment`] finds how the capture sits on the base (rotation,
//!   mirror and offset), even when the capture includes terrain around the
//!   build or covers only part of it;
//! * [`compare`] classifies every base block as built / remaining / wrong and
//!   lists extra blocks;
//! * [`remaining_structure`] builds the schematic of what is left.
//!
//! Block states are compared through a [`PropertyFilter`]: by default,
//! properties the game changes on its own (redstone power, growth, leaf
//! distance, fence connections...) are ignored.

mod align;
mod compare;
mod filter;
mod props;
mod transform;

pub use align::{AlignmentCandidate, find_alignment};
pub use compare::{CompareOptions, CompareStats, Comparison, compare, remaining_structure};
pub use filter::{PropertyFilter, VOLATILE_PROPERTIES, canonical_key, is_air_like, is_derived_connection};
pub use transform::{Mirror, Rotation, Transform};

#[cfg(test)]
mod tests;
