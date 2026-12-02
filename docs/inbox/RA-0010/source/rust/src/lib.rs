//! Module list for the RQ-0010 answer. Drop the three files next to your existing modules and
//! add the `mod` lines to whatever root you already have; this lib.rs exists only so the files
//! can be compiled and unit-tested in isolation (`cargo test`).

pub mod callscan;
pub mod framepace;
pub mod stopfilter;
