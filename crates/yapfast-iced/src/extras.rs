//! The plugins built into Gabbro, after Vencord's: each a switch on
//! Settings' Plugins page, on or off here, and done by the client itself
//! rather than by a plugin's script.

use std::{collections::BTreeMap, path::Path};

use yapfast_core::{i18n::later, message_log};

/// One of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extra {
    /// What `layout.json` keeps it by.
    pub key: &'static str,
    pub name: &'static str,
    pub words: &'static str,
    /// On until it's turned off.
    pub starts: bool,
}

macro_rules! extras {
    ($($id:ident = $key:literal, $name:expr, $words:expr, $starts:literal;)*) => {
        $(pub const $id: Extra = Extra {
            key: $key,
            name: $name,
            words: $words,
            starts: $starts,
        };)*

        /// All of them, the message logger first, then by name.
        pub const ALL: &[Extra] = &[$($id),*];
    };
}

extras! {
    MESSAGE_LOGGER = "message-logger", later("MessageLogger"),
        later("Keeps deleted and edited messages. Deleted ones stay in red, edited ones show what they said before."), true;
    ACCOUNT_PROFILE = "account-server-profile", later("AccountPanelServerProfile"),
        later("Right-click your name at the bottom left to see your profile in this server."), false;
    EXPAND_PROFILES = "always-expand-profiles", later("AlwaysExpandProfiles"),
        later("Clicking a person opens their full profile at once, not the small one."), false;
    ANONYMISE_FILES = "anonymise-files", later("AnonymiseFileNames"),
        later("Files you send get a random name, so their own says nothing about you."), false;
    BACKREADING = "better-backreading", later("BetterBackreading"),
        later("Older messages load well before you scroll up to them."), true;
    BETTER_INVITES = "better-invites", later("BetterInvites"),
        later("Invites show who sent them and when they end."), true;
    UPLOAD_BUTTON = "better-upload-button", later("BetterUploadButton"),
        later("The + picks a file at once. Right-click it for the rest."), false;
    CALL_TIMER = "call-timer", later("CallTimer"),
        later("Shows how long you've been in the call, and how long each person has."), false;
    CHARACTER_COUNTER = "character-counter", later("CharacterCounter"),
        later("Counts your message's letters as you type, over the message box."), false;
    COPY_USER_URLS = "copy-user-urls", later("CopyUserURLs"),
        later("Adds Copy User URL to people's menus."), true;
    COUNTDOWN = "countdown", later("Countdown"),
        later("Send ;in 1h30m and some words, and everyone sees a timer counting down."), true;
    STAY_IN_CALLS = "disable-call-idle", later("DisableCallIdle"),
        later("A DM call you're alone in doesn't end after 3 minutes."), false;
    DOWNLOAD_ALL = "download-all", later("DownloadAllAttachments"),
        later("Adds Save All Files to the menu of a message with more than one."), true;
    FAKE_EMOJI = "fake-nitro", later("FakeNitro"),
        later("Send emoji from any server, anywhere: they go out as small pictures. Emoji only."), false;
    FRIEND_CODES = "friend-codes", later("FriendCodes"),
        later("Links that add you as a friend, made on the Add Friend page."), true;
    FUN_TEXT = "fun-text", later("FunText"),
        later("Start a message with ;mock, ;tiny, ;wide, ;fancy, ;bubble, ;flip, ;clap, ;leet, ;reverse, ;space or ;spoiler and it goes out that way."), true;
    ACTIVITY_TOGGLE = "game-activity-toggle", later("GameActivityToggle"),
        later("A button by the microphone that shows or hides the game you're playing."), false;
    HIDE_SERVERS = "hide-servers", later("HideServers"),
        later("Adds Hide Server to servers' menus. An eye under the list shows them again."), true;
    JUMP_TO_TOP = "jump-to-top", later("JumpToTop"),
        later("An arrow over the chat goes to the channel's very first message."), false;
    FAVOURITES_FIRST = "favourite-emoji-first", later("FavoriteEmojiFirst"),
        later("Your favorite emoji come first when you type a colon and a name."), true;
    MEMBER_COUNT = "member-count", later("MemberCount"),
        later("How many are online, how many there are and how many are in voice, over the member list."), false;
    MENTION_AVATARS = "mention-avatars", later("MentionAvatars"),
        later("Shows people's pictures inside mentions."), false;
    CLICK_ACTIONS = "click-actions", later("MessageClickActions"),
        later("Double-click a message to reply, or to edit your own. Hold Backspace and click to delete."), false;
    MESSAGE_LINKS = "message-links", later("MessageLinkEmbeds"),
        later("Shows the message a message link leads to, under the link."), true;
    NO_PENDING_COUNT = "no-pending-count", later("NoPendingCount"),
        later("Takes away the red number of waiting friend requests."), false;
    ONE_PING = "one-ping-per-dm", later("OnePingPerDM"),
        later("A DM makes a sound for its first unread message only."), false;
    QUICK_ROLL = "quick-roll", later("QuickRoll"),
        later("Send ;roll 2d6, ;coin or ;8ball and a question, and everyone sees what came of it."), true;
    QUICK_REPLY = "quick-reply", later("QuickReply"),
        later("Ctrl+Up and Ctrl+Down choose the message you reply to. With Shift, the one you edit."), true;
    NO_QUESTS = "questify", later("Questify"),
        later("Takes Quests off the DM list."), false;
    READ_ALL = "read-all", later("ReadAllNotificationsButton"),
        later("A Read All button on the server list marks every server read."), false;
    RELATIONSHIPS = "relationship-notifier", later("RelationshipNotifier"),
        later("Tells you when a friend removes you, or a server or group does."), true;
    REVERSE_SEARCH = "reverse-image-search", later("ReverseImageSearch"),
        later("Adds Search Image to pictures' menus: Google, Yandex, Bing, TinEye and SauceNAO."), true;
    SEND_TIMESTAMPS = "send-timestamps", later("SendTimestamps"),
        later("Type a time in backticks, like `10:30 PM`, and everyone sees it in their own time zone."), true;
    SERVER_INFO = "server-info", later("ServerInfo"),
        later("Adds Server Info to servers' menus: the owner, dates, boosts, counts and your friends there."), true;
    SILENT_TOGGLE = "silent-message-toggle", later("SilentMessageToggle"),
        later("A bell in the message box that sends your next message without a ping."), false;
    TEXT_FACES = "text-faces", later("TextFaces"),
        later("Type ;shrug, ;lenny, ;tableflip, ;unflip, ;disapprove, ;bear, ;cry, ;happy, ;fight, ;sparkle, ;sunglasses or ;sleepy anywhere in a message."), true;
    TRANSLATE = "translate", later("Translate"),
        later("Adds Translate to messages' menus, which opens the message in Google Translate."), true;
    TYPING_INDICATOR = "typing-indicator", later("TypingIndicator"),
        later("Dots on a channel while someone types there."), false;
    TYPING_TWEAKS = "typing-tweaks", later("TypingTweaks"),
        later("Pictures and role colors of who's typing, over the message box."), false;
    NARRATOR = "vc-narrator", later("VcNarrator"),
        later("Says out loud who joins and leaves your call."), false;
    VOICE_REJOIN = "voice-rejoin", later("VoiceRejoin"),
        later("Goes back into your call when the app restarts within a few minutes."), false;
    WAIT_FOR_SLOT = "wait-for-slot", later("WaitForSlot"),
        later("Click a full voice channel to be put in as soon as someone leaves."), true;
}

/// Which are on, where that was chosen, and what the message logger keeps.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct Extras {
    chosen: BTreeMap<String, bool>,
    pub log: message_log::Settings,
    /// Deleted messages lie on a red ground rather than in red words.
    pub log_ground: bool,
    /// The servers hidden from the list, by their server ids.
    pub hidden_servers: std::collections::BTreeSet<String>,
    /// The call this account is in, and when that was last so, in Unix
    /// seconds: what VoiceRejoin goes back into.
    pub last_call: Option<(String, u64)>,
}

impl Extras {
    pub fn on(&self, extra: Extra) -> bool {
        self.chosen.get(extra.key).copied().unwrap_or(extra.starts)
    }

    pub fn set(&mut self, extra: Extra, on: bool) {
        if on == extra.starts {
            self.chosen.remove(extra.key);
        } else {
            self.chosen.insert(extra.key.to_owned(), on);
        }
    }

    /// Those whose work is the core's.
    pub fn flags(&self) -> yapfast_core::extras::Flags {
        yapfast_core::extras::Flags {
            send_timestamps: self.on(SEND_TIMESTAMPS),
            fun_text: self.on(FUN_TEXT),
            countdown: self.on(COUNTDOWN),
            faces: self.on(TEXT_FACES),
            dice: self.on(QUICK_ROLL),
            anonymise_files: self.on(ANONYMISE_FILES),
            message_links: self.on(MESSAGE_LINKS),
            relationships: self.on(RELATIONSHIPS),
            fake_emoji: self.on(FAKE_EMOJI),
            stay_in_calls: self.on(STAY_IN_CALLS),
            mention_pictures: self.on(MENTION_AVATARS),
            no_quests: self.on(NO_QUESTS),
        }
    }

    /// Hands the core what of these is its own to do. `root` is the folder
    /// Gabbro keeps its files in.
    pub fn apply(&self, root: &Path) {
        message_log::configure(
            message_log::Settings {
                on: self.on(MESSAGE_LOGGER),
                ..self.log
            },
            root.join("message-log"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_choice_that_differs_is_kept() {
        let mut extras = Extras::default();
        assert!(extras.on(MESSAGE_LOGGER));
        extras.set(MESSAGE_LOGGER, false);
        assert!(!extras.on(MESSAGE_LOGGER));
        let kept = serde_json::to_value(&extras).unwrap();
        assert_eq!(serde_json::from_value::<Extras>(kept).unwrap(), extras);
        extras.set(MESSAGE_LOGGER, true);
        assert_eq!(extras, Extras::default());
    }

    #[test]
    fn each_has_a_key_of_its_own() {
        let mut keys: Vec<_> = ALL.iter().map(|extra| extra.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), ALL.len());
    }
}
