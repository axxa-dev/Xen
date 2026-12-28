//! The cases of `src/picture/spoiled.rs`, made by a fuzzer that sees which way each takes. In `extensions/lend`:
//! `cargo fuzz run loan --sanitizer none -- -jobs=4 -max_len=16384 fuzz/corpus/loan tests/loans`. Without a sanitizer
//! the stable toolchain is enough, and there is nothing unsafe in the package for one to find.
#![no_main]
use libfuzzer_sys::{fuzz_mutator, fuzz_target, fuzzer_mutate};
use std::cell::RefCell;
use xen::Typeface;
use xen_lend::picture::spoiled::{Dice, Player, spoil};

thread_local!(static PLAYER: RefCell<Player> = {
    let face = Typeface::embedded(ttf_noto_sans::REGULAR).expect("it is a face");
    RefCell::new(Player::new(&face))
});

fuzz_target!(|case: &[u8]| PLAYER.with_borrow_mut(|player| player.play(case)));

fuzz_mutator!(|case: &mut [u8], size: usize, most: usize, seed: u32| {
    if seed.is_multiple_of(3) {
        return fuzzer_mutate(case, size, most);
    }
    let old = &case[..size];
    let new = spoil(old, old, &mut Dice(seed.into()));
    let len = new.len().min(most);
    case[..len].copy_from_slice(&new[..len]);
    len
});
