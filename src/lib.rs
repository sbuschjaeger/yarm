//! Internal verification entry point for YARM (`publish = false`).
//!
//! This crate target is NOT a public library API. It exists solely so
//! out-of-tree verification harnesses (`fuzz/`, Kani proofs, and integration
//! checks) execute the exact same pure functions used by the `yarm` binary
//! without duplicating code or exporting the GTK UI layer.

#[doc(hidden)]
pub mod formatting;
#[doc(hidden)]
pub mod verify;
