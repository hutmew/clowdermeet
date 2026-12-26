//! What the tests share. The tests with fakes need Docker for their database, and nothing else.
#![allow(dead_code)] // Each test program needs a different part.

pub mod clicks;
pub mod database;
pub mod fakes;
pub mod live;
pub mod people;
