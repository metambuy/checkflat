//! Project archives (Sprint 8b, D-035): one project with its files as a `.zip`, from the phone to the
//! laptop. [`format`] says what is in the file and which rows are accepted, in both directions;
//! [`export`] writes one; [`import`] reads one, which is **untrusted input**.
pub mod export;
pub mod format;
pub mod import;
