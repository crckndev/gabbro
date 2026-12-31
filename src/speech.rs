//! Speak Message on Windows: the system's own voice (SAPI), which Discord's
//! client speaks with too. Its thread starts with the first message and ends
//! when nothing has been said for a while, so it costs nothing till then.

use std::sync::{Mutex, mpsc};
use std::time::Duration;

/// What the voice is asked: an item and its words, or quiet.
type Asked = Option<(String, String)>;

static VOICE: Mutex<Option<mpsc::Sender<Asked>>> = Mutex::new(None);
/// The item being said.
static SAYING: Mutex<Option<String>> = Mutex::new(None);

/// How long the thread waits for more to say.
const IDLE: Duration = Duration::from_secs(60);

/// Gives the window the system's voice.
pub fn install() {
    yapfast_iced::speech::install(yapfast_iced::speech::Voice { say, saying });
}

fn saying() -> Option<String> {
    SAYING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

fn say(asked: Asked) {
    let mut voice = VOICE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let asked = match voice.as_ref() {
        Some(running) => match running.send(asked) {
            Ok(()) => return,
            Err(mpsc::SendError(asked)) => asked,
        },
        None => asked,
    };
    if asked.is_none() {
        return;
    }
    let (sender, receiver) = mpsc::channel();
    let _ = sender.send(asked);
    let started = std::thread::Builder::new()
        .name("speech".into())
        .spawn(move || {
            if let Err(error) = speak(&receiver) {
                tracing::warn!(%error, "the system's voice failed");
            }
            *SAYING
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        });
    *voice = started.is_ok().then_some(sender);
}

fn speak(asked: &mpsc::Receiver<Asked>) -> windows::core::Result<()> {
    use windows::{
        Win32::{
            Media::Speech::{
                ISpVoice, SPF_ASYNC, SPF_IS_NOT_XML, SPF_PURGEBEFORESPEAK, SpVoice,
            },
            System::Com::{
                CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
        },
        core::HSTRING,
    };
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: this thread's CoInitializeEx succeeded.
            unsafe { CoUninitialize() };
        }
    }
    // SAFETY: the thread is this function's alone.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
    let _com = Com;
    // SAFETY: COM is up on this thread for as long as the voice lives.
    let voice: ISpVoice = unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL) }?;
    let now = |item: Option<String>| {
        *SAYING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = item;
    };
    let purge = (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0 | SPF_IS_NOT_XML.0) as u32;
    loop {
        // While it speaks, look now and then whether it's done.
        let busy = saying().is_some();
        let wait = if busy { Duration::from_millis(100) } else { IDLE };
        match asked.recv_timeout(wait) {
            Ok(Some((item, words))) => {
                let words = HSTRING::from(words);
                // SAFETY: the words live until the call returns; SAPI copies them.
                unsafe { voice.Speak(&words, purge, None) }?;
                now(Some(item));
            }
            Ok(None) => {
                // SAFETY: as above; no words, which only stops it.
                unsafe { voice.Speak(&HSTRING::new(), purge, None) }?;
                now(None);
            }
            Err(mpsc::RecvTimeoutError::Timeout) if busy => {
                // SAFETY: the voice is this thread's.
                let waited = unsafe { voice.WaitUntilDone(0) }.is_ok();
                // SAFETY: as above.
                if waited && unsafe { done(&voice) } {
                    now(None);
                }
            }
            Err(_) => return Ok(()),
        }
    }
}

/// Whether `voice` has said everything.
///
/// # Safety
/// `voice` belongs to the calling thread.
unsafe fn done(voice: &windows::Win32::Media::Speech::ISpVoice) -> bool {
    use windows::Win32::Media::Speech::{SPRS_DONE, SPVOICESTATUS};
    let mut status = SPVOICESTATUS::default();
    let mut bookmark = windows::core::PWSTR::null();
    // SAFETY: both are written before the call returns.
    let asked = unsafe { voice.GetStatus(&mut status, &mut bookmark) };
    // SAFETY: SAPI hands over the bookmark's words, or nothing, to be freed.
    unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(bookmark.0.cast())) };
    asked.is_ok() && status.dwRunningState == SPRS_DONE.0 as u32
}
