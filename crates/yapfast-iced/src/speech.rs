//! Speak Message: a message read out by the system's own voice, as Discord's
//! is. The voice belongs to the program around the window, which gives it here
//! as it starts; without one (in the tests) nothing is said.

use std::sync::OnceLock;

/// Whether a message's menu offers it.
pub const ABLE: bool = cfg!(windows);

/// The system's voice.
pub struct Voice {
    /// Says a message's words, by its item, in place of what it's saying; or
    /// falls quiet.
    pub say: fn(Option<(String, String)>),
    /// The item it's saying.
    pub saying: fn() -> Option<String>,
}

static VOICE: OnceLock<Voice> = OnceLock::new();

/// Gives the window the system's voice.
pub fn install(voice: Voice) {
    let _ = VOICE.set(voice);
}

/// Whether `item` is being said.
pub fn speaking(item: &str) -> bool {
    VOICE
        .get()
        .is_some_and(|voice| (voice.saying)().as_deref() == Some(item))
}

/// Says `item`'s `words`, or stops saying them.
pub fn toggle(item: &str, words: &str) {
    if let Some(voice) = VOICE.get() {
        (voice.say)((!speaking(item)).then(|| (item.to_owned(), words.to_owned())));
    }
}

/// Says `words` in place of what it's saying.
pub fn say(item: &str, words: &str) {
    if let Some(voice) = VOICE.get() {
        (voice.say)(Some((item.to_owned(), words.to_owned())));
    }
}
