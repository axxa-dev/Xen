//! What the probes of several windows have in common: the desktop as a person has it, and the `windows` example as it is
//! told and answers.
#![cfg(windows)]

use std::time::Duration;

pub mod desktop;
pub mod example;
pub mod keeper;

/// What a step comes to: what it found, or what is wrong.
pub type Outcome<T = ()> = Result<T, String>;

pub fn ok(what: &str) {
    println!("ok   {what}");
}

pub fn check(holds: bool, what: &str) -> Outcome {
    if holds {
        ok(what);
        Ok(())
    } else {
        Err(what.to_owned())
    }
}

pub fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
