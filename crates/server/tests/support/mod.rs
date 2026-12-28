//! What the tests share. The tests with fakes need Docker for their database, and nothing else.
#![allow(dead_code)] // Each test program needs a different part.

pub mod certificates;
pub mod clicks;
pub mod database;
pub mod devices;
pub mod fakes;
pub mod live;
pub mod mail;
pub mod people;
pub mod program;
pub mod services;
pub mod texts;
