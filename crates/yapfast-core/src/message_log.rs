//! The message logger, as Vencord's plugin of that name keeps one: a message
//! that is deleted stays where it was, marked, and one that is edited keeps
//! what it said before.
//!
//! Discord only says that a message went, never what it said, so what stays is
//! what this account had already received: the messages of the channels opened,
//! and of the others the newest [`HEARD`] that came while Gabbro ran.
//! Everything stays on this device. With [`Settings::saved`] it's written to
//! the log's folder, a file for each channel, and is still there after a
//! restart; without, it goes as Gabbro closes.

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use yapfast_discord::message::Message;

/// What the log keeps, and of whose messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub on: bool,
    pub deletes: bool,
    pub edits: bool,
    /// Kept on this device, so it's still there after a restart.
    pub saved: bool,
    pub ignore_own: bool,
    pub ignore_bots: bool,
    /// Says when a message that called on this account is deleted.
    pub pings: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            on: true,
            deletes: true,
            edits: true,
            saved: true,
            ignore_own: false,
            ignore_bots: false,
            pings: true,
        }
    }
}

/// What a message said until it was edited, in Discord's own form, and when
/// that was, in Unix milliseconds; and for the log's window, who wrote it,
/// in which server and what it said then.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Past {
    pub content: String,
    pub at: u64,
    pub author: String,
    pub author_id: String,
    pub guild: Option<String>,
    pub after: String,
}

/// A deleted message, and when it was seen to go, in Unix milliseconds.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Gone {
    pub message: Message,
    pub at: u64,
    /// It called on this account.
    #[serde(default)]
    pub pinged: bool,
}

/// One message of the log, as the log's window lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Logged {
    pub guild: Option<String>,
    pub channel: String,
    pub id: String,
    pub author: String,
    pub author_id: String,
    /// What it says, or said as it went; and what it said before, oldest
    /// first.
    pub said: String,
    pub before: Vec<String>,
    /// How many files it had.
    pub files: usize,
    /// When it went or was last edited, in Unix seconds.
    pub at: u64,
    pub deleted: bool,
    /// It called on this account, and went.
    pub pinged: bool,
}

/// How many deleted messages a channel keeps, and how many of its messages
/// keep what they said before; the oldest go first.
const PER_CHANNEL: usize = 500;
/// How many versions of one message are kept.
const VERSIONS: usize = 25;
/// How many of the newest messages in channels that aren't open are held, to
/// know what one said when it goes.
const HEARD: usize = 600;
/// How many channels' logs stay in memory; the others are read again.
const CHANNELS: usize = 40;

/// A channel's log, by its messages' ids.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Channel {
    gone: BTreeMap<u64, Gone>,
    past: BTreeMap<u64, Vec<Past>>,
    #[serde(skip)]
    changed: bool,
}

#[derive(Default)]
struct Log {
    settings: Option<Settings>,
    folder: Option<PathBuf>,
    channels: HashMap<String, Channel>,
    /// The channels in memory, the one used last at the back.
    used: VecDeque<String>,
    heard: VecDeque<Message>,
}

static ON: AtomicBool = AtomicBool::new(false);
static LOG: Mutex<Option<Log>> = Mutex::new(None);
/// Counts what's forgotten or set anew, so rows made with the log are made
/// again.
static VERSION: AtomicU64 = AtomicU64::new(0);
/// Counts every deleted message kept or forgotten.
static GONE: AtomicU64 = AtomicU64::new(0);

pub fn version() -> u64 {
    VERSION.load(Ordering::Relaxed)
}

/// What [`gone`] gives is the same while this is.
pub fn gone_version() -> u64 {
    GONE.load(Ordering::Relaxed)
}

fn log() -> MutexGuard<'static, Option<Log>> {
    LOG.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether anything is logged: asked before the lock for each message.
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Starts, changes or stops the log, which keeps its files in `folder`.
/// Turned off it forgets what it holds, but leaves the files.
pub fn configure(settings: Settings, folder: PathBuf) {
    let mut log = log();
    ON.store(settings.on, Ordering::Relaxed);
    VERSION.fetch_add(1, Ordering::Relaxed);
    GONE.fetch_add(1, Ordering::Relaxed);
    if !settings.on {
        *log = None;
        return;
    }
    let log = log.get_or_insert_with(Log::default);
    log.settings = Some(settings);
    log.folder = Some(folder);
}

impl Log {
    fn settings(&self) -> Settings {
        self.settings.unwrap_or_default()
    }

    fn path(&self, channel: &str) -> Option<PathBuf> {
        // Discord's ids are digits; anything else is no channel of its.
        if !self.settings().saved || channel.is_empty() || !channel.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        Some(self.folder.as_ref()?.join(format!("{channel}.json")))
    }

    /// A channel's log, read from its file the first time.
    fn channel(&mut self, channel: &str) -> &mut Channel {
        if !self.channels.contains_key(channel) {
            let kept = self
                .path(channel)
                .and_then(|path| std::fs::read(path).ok())
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            self.channels.insert(channel.to_owned(), kept);
        }
        if self.used.back().is_none_or(|last| last != channel) {
            self.used.retain(|used| used != channel);
            self.used.push_back(channel.to_owned());
        }
        // One read long ago is read again if it's wanted; without files
        // there's nowhere to read it from, so it stays.
        while self.settings().saved && self.used.len() > CHANNELS {
            let Some(oldest) = self.used.pop_front() else {
                break;
            };
            self.write(&oldest);
            self.channels.remove(&oldest);
        }
        self.channels.entry(channel.to_owned()).or_default()
    }

    /// Writes a channel's log if it changed.
    fn write(&mut self, channel: &str) {
        let Some(path) = self.path(channel) else {
            return;
        };
        let Some(kept) = self.channels.get_mut(channel).filter(|kept| kept.changed) else {
            return;
        };
        kept.changed = false;
        let written = if kept.gone.is_empty() && kept.past.is_empty() {
            match std::fs::remove_file(&path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            }
        } else {
            let folder = path.parent().map(std::path::Path::to_owned).unwrap_or_default();
            std::fs::create_dir_all(&folder).and_then(|()| {
                let bytes = serde_json::to_vec(kept).map_err(std::io::Error::other)?;
                let mut file = tempfile::NamedTempFile::new_in(&folder)?;
                std::io::Write::write_all(&mut file, &bytes)?;
                file.persist(&path).map(|_| ()).map_err(|error| error.error)
            })
        };
        if let Err(error) = written {
            tracing::warn!(%error, "couldn't write the message log");
        }
    }

    /// Whether `message` is one the settings leave out.
    fn ignores(&self, message: &Message, me: &str) -> bool {
        let settings = self.settings();
        message.ephemeral
            || (settings.ignore_own && message.author_id == me)
            || (settings.ignore_bots && message.bot)
    }
}

/// Lets go of the oldest entries past [`PER_CHANNEL`].
fn trim<T>(kept: &mut BTreeMap<u64, T>) {
    while kept.len() > PER_CHANNEL {
        kept.pop_first();
    }
}

/// A message came in a channel that isn't open: held for a while, in case it
/// goes.
pub fn heard(message: &Message) {
    if !on() || message.ephemeral || message.system.is_some() {
        return;
    }
    if let Some(log) = log().as_mut() {
        log.heard.push_back(message.clone());
        while log.heard.len() > HEARD {
            log.heard.pop_front();
        }
    }
}

/// One of the messages held, if it still is.
pub fn recall(channel: &str, id: &str) -> Option<Message> {
    let log = log();
    log.as_ref()?
        .heard
        .iter()
        .rev()
        .find(|message| message.id == id && message.channel_id == channel)
        .cloned()
}

/// A message in a channel that isn't open was edited: what it said is kept,
/// if it's still held.
pub fn edited_elsewhere(message: &Message, me: &str) {
    if !on() {
        return;
    }
    if let Some(before) = recall(&message.channel_id, &message.id) {
        edited(&before, message.guild_id.as_deref(), &message.content, me);
        if let Some(log) = log().as_mut()
            && let Some(held) = log.heard.iter_mut().rev().find(|held| held.id == message.id)
        {
            *held = message.clone();
        }
    }
}

/// `message` was deleted: it's kept as it last was. `me` is this account;
/// whether to say that it called on it.
pub fn deleted(message: Message, me: &str) -> bool {
    if !on() {
        return false;
    }
    let mut log = log();
    let Some(log) = log.as_mut() else {
        return false;
    };
    if !log.settings().deletes || log.ignores(&message, me) {
        return false;
    }
    let pinged = message.author_id != me && message.mentions.iter().any(|user| user == me);
    let tells = pinged && log.settings().pings;
    let channel = message.channel_id.clone();
    let kept = log.channel(&channel);
    let first = !kept.gone.contains_key(&message.order());
    kept.gone.entry(message.order()).or_insert(Gone {
        message,
        at: crate::clock::now_ms(),
        pinged,
    });
    trim(&mut kept.gone);
    kept.changed = true;
    GONE.fetch_add(1, Ordering::Relaxed);
    tells && first
}

/// Everything in the log, the latest first: what's in memory, and the other
/// channels' files.
pub fn all() -> Vec<Logged> {
    if !on() {
        return Vec::new();
    }
    let mut log = log();
    let Some(log) = log.as_mut() else {
        return Vec::new();
    };
    let mut listed = Vec::new();
    for (channel, kept) in &log.channels {
        list(channel, kept, &mut listed);
    }
    if let Some(folder) = &log.folder {
        for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = file.path();
            let Some(channel) = path
                .file_stem()
                .and_then(|name| name.to_str())
                .filter(|name| name.bytes().all(|b| b.is_ascii_digit()))
            else {
                continue;
            };
            if log.channels.contains_key(channel) {
                continue;
            }
            if let Some(kept) = std::fs::read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Channel>(&bytes).ok())
            {
                list(channel, &kept, &mut listed);
            }
        }
    }
    listed.sort_by_key(|one| std::cmp::Reverse(one.at));
    listed
}

/// A channel's log as the window lists it.
fn list(channel: &str, kept: &Channel, listed: &mut Vec<Logged>) {
    for (order, gone) in &kept.gone {
        let message = &gone.message;
        listed.push(Logged {
            guild: message.guild_id.clone(),
            channel: channel.to_owned(),
            id: message.id.clone(),
            author: message.author.clone(),
            author_id: message.author_id.clone(),
            said: message.content.clone(),
            before: kept
                .past
                .get(order)
                .map(|versions| versions.iter().map(|past| past.content.clone()).collect())
                .unwrap_or_default(),
            files: message.attachments.len(),
            at: gone.at / 1000,
            deleted: true,
            pinged: gone.pinged,
        });
    }
    for (order, versions) in &kept.past {
        let Some(last) = versions.last().filter(|_| !kept.gone.contains_key(order)) else {
            continue;
        };
        listed.push(Logged {
            guild: last.guild.clone(),
            channel: channel.to_owned(),
            id: order.to_string(),
            author: last.author.clone(),
            author_id: last.author_id.clone(),
            said: last.after.clone(),
            before: versions.iter().map(|past| past.content.clone()).collect(),
            files: 0,
            at: last.at / 1000,
            deleted: false,
            pinged: false,
        });
    }
}

/// `before`, in the server `guild` or a DM, now says something else: what it
/// said is kept.
pub fn edited(before: &Message, guild: Option<&str>, content: &str, me: &str) {
    if !on() || before.content == content || before.content.is_empty() {
        return;
    }
    let mut log = log();
    let Some(log) = log.as_mut() else { return };
    if !log.settings().edits || log.ignores(before, me) {
        return;
    }
    let kept = log.channel(&before.channel_id);
    let versions = kept.past.entry(before.order()).or_default();
    versions.push(Past {
        content: before.content.clone(),
        at: crate::clock::now_ms(),
        author: before.author.clone(),
        author_id: before.author_id.clone(),
        guild: guild.map(str::to_owned),
        after: content.to_owned(),
    });
    if versions.len() > VERSIONS {
        versions.remove(0);
    }
    trim(&mut kept.past);
    kept.changed = true;
}

/// The deleted messages of `channel` from the message `since` up to `until`,
/// oldest first, but for those in `shown`.
pub fn gone(channel: &str, since: u64, until: u64, shown: &dyn Fn(u64) -> bool) -> Vec<Gone> {
    if !on() {
        return Vec::new();
    }
    let mut log = log();
    let Some(log) = log.as_mut() else {
        return Vec::new();
    };
    if !log.settings().deletes || since > until {
        return Vec::new();
    }
    log.channel(channel)
        .gone
        .range(since..=until)
        .filter(|(order, _)| !shown(**order))
        .map(|(_, gone)| gone.clone())
        .collect()
}

/// What a message said before its edits, oldest first.
pub fn past(channel: &str, order: u64) -> Vec<Past> {
    if !on() {
        return Vec::new();
    }
    let mut log = log();
    let Some(log) = log.as_mut() else {
        return Vec::new();
    };
    if !log.settings().edits {
        return Vec::new();
    }
    log.channel(channel)
        .past
        .get(&order)
        .cloned()
        .unwrap_or_default()
}

/// Forgets one message: a deleted one goes from its channel, and an edited one
/// loses what it said before.
pub fn forget(channel: &str, order: u64) {
    VERSION.fetch_add(1, Ordering::Relaxed);
    GONE.fetch_add(1, Ordering::Relaxed);
    if let Some(log) = log().as_mut() {
        let kept = log.channel(channel);
        let gone = kept.gone.remove(&order).is_some();
        let past = kept.past.remove(&order).is_some();
        kept.changed |= gone || past;
        log.write(channel);
    }
}

/// Forgets everything kept of `channel`.
pub fn clear(channel: &str) {
    VERSION.fetch_add(1, Ordering::Relaxed);
    GONE.fetch_add(1, Ordering::Relaxed);
    if let Some(log) = log().as_mut() {
        let kept = log.channel(channel);
        *kept = Channel {
            changed: true,
            ..Channel::default()
        };
        log.write(channel);
    }
}

/// Whether anything of `channel` is kept.
pub fn keeps(channel: &str) -> bool {
    on() && log().as_mut().is_some_and(|log| {
        let kept = log.channel(channel);
        !kept.gone.is_empty() || !kept.past.is_empty()
    })
}

/// Forgets every channel, on this device too.
pub fn clear_all() {
    VERSION.fetch_add(1, Ordering::Relaxed);
    GONE.fetch_add(1, Ordering::Relaxed);
    if let Some(log) = log().as_mut() {
        log.channels.clear();
        log.used.clear();
        log.heard.clear();
        if let Some(folder) = &log.folder {
            let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
            for file in files {
                let path = file.path();
                // Only the log's own: ids with `.json`.
                let own = path.extension().is_some_and(|kind| kind == "json")
                    && path
                        .file_stem()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.bytes().all(|b| b.is_ascii_digit()));
                if own && let Err(error) = std::fs::remove_file(&path) {
                    tracing::warn!(%error, "couldn't remove a message log");
                }
            }
        }
    }
}

/// Writes what changed: every so often, and as Gabbro closes.
pub fn save() {
    if !on() {
        return;
    }
    if let Some(log) = log().as_mut() {
        let changed: HashSet<String> = log
            .channels
            .iter()
            .filter(|(_, kept)| kept.changed)
            .map(|(channel, _)| channel.clone())
            .collect();
        for channel in changed {
            log.write(&channel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The log is one for the process, so its tests take turns.
    static TURN: Mutex<()> = Mutex::new(());

    fn message(id: u64, content: &str) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id.to_string(), "channel_id": "7", "nonce": null,
            "author_id": "1", "author": "Ann", "content": content, "system": null,
            "edited": false, "reply": null, "attachments": [], "embeds": [],
            "reactions": [], "editable": true,
        }))
        .expect("a message")
    }

    fn started(folder: &std::path::Path, settings: Settings) {
        *log() = None;
        configure(settings, folder.to_owned());
    }

    #[test]
    fn a_deleted_message_stays_and_comes_back_after_a_restart() {
        let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let folder = tempfile::tempdir().expect("a folder");
        started(folder.path(), Settings::default());
        deleted(message(20, "gone"), "9");
        let kept = gone("7", 0, u64::MAX, &|_| false);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].message.content, "gone");
        assert!(gone("7", 21, u64::MAX, &|_| false).is_empty(), "not in the window");
        assert!(gone("7", 0, u64::MAX, &|order| order == 20).is_empty());
        save();
        assert!(folder.path().join("7.json").exists());

        started(folder.path(), Settings::default());
        assert_eq!(gone("7", 0, u64::MAX, &|_| false).len(), 1);
        forget("7", 20);
        assert!(!folder.path().join("7.json").exists(), "the last one went");
        configure(Settings { on: false, ..Settings::default() }, folder.path().to_owned());
    }

    #[test]
    fn an_edited_message_keeps_what_it_said() {
        let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let folder = tempfile::tempdir().expect("a folder");
        started(folder.path(), Settings { saved: false, ..Settings::default() });
        let first = message(20, "one");
        edited(&first, None, "one", "9");
        assert!(past("7", 20).is_empty(), "an embed that loads isn't an edit");
        edited(&first, None, "two", "9");
        edited(&message(20, "two"), None, "three", "9");
        let said: Vec<String> = past("7", 20).into_iter().map(|past| past.content).collect();
        assert_eq!(said, ["one", "two"]);
        save();
        assert!(!folder.path().join("7.json").exists(), "nothing on the disk");
        configure(Settings { on: false, ..Settings::default() }, folder.path().to_owned());
    }

    #[test]
    fn what_the_settings_leave_out_isnt_kept() {
        let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let folder = tempfile::tempdir().expect("a folder");
        started(
            folder.path(),
            Settings { ignore_own: true, ignore_bots: true, saved: false, ..Settings::default() },
        );
        deleted(message(20, "mine"), "1");
        let mut bot = message(21, "beep");
        bot.bot = true;
        deleted(bot, "9");
        deleted(message(22, "theirs"), "9");
        assert_eq!(gone("7", 0, u64::MAX, &|_| false).len(), 1);
        heard(&message(23, "elsewhere"));
        assert_eq!(recall("7", "23").map(|found| found.content).as_deref(), Some("elsewhere"));
        assert!(recall("8", "23").is_none());
        configure(Settings { on: false, ..Settings::default() }, folder.path().to_owned());
        assert!(!on() && gone("7", 0, u64::MAX, &|_| false).is_empty());
    }
}
