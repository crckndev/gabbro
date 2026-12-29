//! The name this account chose to see itself by: shown wherever its own name
//! would be, on this device alone. Nothing here reaches Discord, whose
//! servers and other clients go on showing the real one.

use std::sync::{
    RwLock,
    atomic::{AtomicU64, Ordering},
};

/// Whose name it is, 0 while there's none, which most lookups stop at.
static WHO: AtomicU64 = AtomicU64::new(0);
static NAME: RwLock<Option<&'static str>> = RwLock::new(None);
/// Counts its changes, so what was made with the last one is made again.
static VERSION: AtomicU64 = AtomicU64::new(0);

/// Shows `user` as `name` from now on, or by their own name again.
pub fn set(user: Option<&str>, name: Option<&str>) {
    let user = user.and_then(|user| user.parse::<u64>().ok()).unwrap_or(0);
    let mut kept = NAME.write().unwrap_or_else(|poisoned| poisoned.into_inner());
    let who = if name.is_some() { user } else { 0 };
    if *kept == name && WHO.load(Ordering::Relaxed) == who {
        return;
    }
    // A few bytes each time it changes, for as long as the app runs: names
    // are lent out from here as they are from the ones Discord sent.
    *kept = name.map(|name| &*Box::leak(name.to_owned().into_boxed_str()));
    WHO.store(who, Ordering::Relaxed);
    VERSION.fetch_add(1, Ordering::Relaxed);
}

/// The name `user` is shown by here, when it isn't their own.
pub fn of(user: u64) -> Option<&'static str> {
    if user == 0 || WHO.load(Ordering::Relaxed) != user {
        return None;
    }
    *NAME.read().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn version() -> u64 {
    VERSION.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_one_who_chose_it_is_shown_by_it() {
        const ME: u64 = 4_611_686_018_427_387_904;
        let before = version();
        set(Some(&ME.to_string()), Some("x"));
        assert_eq!(of(ME), Some("x"));
        assert_eq!(of(ME + 1), None);
        assert!(version() > before);
        // Anything goes: spaces, symbols, emoji.
        set(Some(&ME.to_string()), Some(" \u{2744}\u{fe0f} "));
        assert_eq!(of(ME), Some(" \u{2744}\u{fe0f} "));
        set(Some(&ME.to_string()), None);
        assert_eq!(of(ME), None);
    }
}
