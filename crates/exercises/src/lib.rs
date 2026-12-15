//! Component-only native exercise runner core (rust-22): the sandboxed
//! child lifecycle, CPU, memory and wall limits, repeated CPU-time scaling
//! measurements, the complexity decision, the comparison modes and grading.
//! No production route selects it yet. `reference` holds the native
//! reference solutions and scaling generators of the ported exercises.

pub mod catalog;
pub mod compare;
pub mod decide;
pub mod plant;
pub mod py;
pub mod reference;
pub mod runner;
pub mod synthetic;
