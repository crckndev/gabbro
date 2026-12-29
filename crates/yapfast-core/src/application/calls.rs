//! Joining and switching calls, and answering them, and the sounds they make.

use super::*;
use crate::sounds::Sound;

/// The sounds a change in the call makes, by the rules of Discord's client:
/// joining as the connection starts, its dropping and coming back, being
/// moved, and, while it holds, streams starting and stopping, their viewers,
/// others coming and going, and this account's camera. Of those in one call
/// only the first of a change sounds, the camera's beside it. Those a DM call
/// is still ringing make none until they answer.
pub(super) fn call_sounds(before: &voice::State, after: &voice::State) -> Vec<Effect> {
    let connected = |state: &voice::State| state.phase == Phase::Connected;
    let starts = |state: &voice::State| matches!(state.phase, Phase::Joining | Phase::Connected);
    let here = |state: &voice::State| matches!(state.phase, Phase::Connected | Phase::Reconnecting);
    let other_room = before.room != after.room;
    let mut sounds = Vec::new();
    if here(before) && here(after) && other_room {
        sounds.push(Sound::Moved);
    } else if connected(before) && connected(after) {
        sounds.extend(room_sound(before, after));
        sounds.extend(camera_sound(before, after));
    } else {
        if connected(before) {
            sounds.push(Sound::Disconnect);
        }
        if starts(after) && (!starts(before) || other_room) {
            sounds.push(Sound::Join);
        }
    }
    sounds.into_iter().map(Effect::Sound).collect()
}

/// The most people, or viewers, whose coming and going still sounds.
const MOST_HEARD: usize = 25;

/// What a change among the people of one call sounds like, in the order
/// Discord's client looks for it.
fn room_sound(before: &voice::State, after: &voice::State) -> Option<Sound> {
    let people = |state: &voice::State| {
        let others = state.participants.iter();
        others.filter(|person| !person.local && person.connected).count()
    };
    let (were, are) = (people(before), people(after));
    let (viewers_were, viewers_are) = (viewers(before), viewers(after));
    // The same stream's, still going on.
    let watched = viewers_were
        .zip(viewers_are)
        .filter(|(were, are)| were.0 == are.0 && were.1 <= MOST_HEARD)
        .map(|(were, are)| (were.1, are.1));
    if let Some(sound) = stream_sound(before, after) {
        Some(sound)
    } else if watched.is_some_and(|(were, are)| are > were) {
        Some(Sound::ViewerJoin)
    } else if were <= MOST_HEARD && are > were {
        Some(Sound::Join)
    } else if were <= MOST_HEARD && are < were {
        Some(Sound::Leave)
    } else if watched.is_some_and(|(were, are)| are < were) {
        Some(Sound::ViewerLeave)
    } else {
        None
    }
}

/// This account's camera coming on or going off while it stays in a call.
fn camera_sound(before: &voice::State, after: &voice::State) -> Option<Sound> {
    let filming = |state: &voice::State| state.camera_phase == voice::CameraPhase::On;
    let here = before.phase == Phase::Connected && after.phase == Phase::Connected;
    match (filming(before), filming(after)) {
        (false, true) if here => Some(Sound::CameraOn),
        (true, false) if here => Some(Sound::CameraOff),
        _ => None,
    }
}

/// Anyone going live, this account included once others can watch; or a
/// stream ending that this account shared or watched, no one else's.
fn stream_sound(before: &voice::State, after: &voice::State) -> Option<Sound> {
    // This account's own, as none.
    fn streaming(state: &voice::State) -> HashSet<Option<&str>> {
        let mine = state
            .sharing
            .as_ref()
            .is_some_and(|sharing| sharing.phase == voice::SharePhase::Live);
        state
            .participants
            .iter()
            .filter(|person| !person.local && person.connected && person.streaming)
            .map(|person| Some(person.id.as_str()))
            .chain(mine.then_some(None))
            .collect()
    }
    let (were, are) = (streaming(before), streaming(after));
    let seen = |stream: &&Option<&str>| {
        stream.is_none_or(|user| before.watching.iter().any(|watching| watching.user == user))
    };
    if !are.is_subset(&were) {
        Some(Sound::StreamStart)
    } else if were.difference(&are).any(|stream| seen(&stream)) {
        Some(Sound::StreamStop)
    } else {
        None
    }
}

/// The stream whose viewers sound, by its streamer's id or none for this
/// account's, and how many others watch it: the only one shared or watched,
/// or this account's of several. None while it still opens.
fn viewers(state: &voice::State) -> Option<(Option<&str>, usize)> {
    let me = state.participants.iter().find(|person| person.local);
    let me = me.map(|person| person.id.as_str());
    let others = |viewers: &[String]| {
        let others = viewers.iter().filter(|viewer| Some(viewer.as_str()) != me);
        others.count()
    };
    let mine = state.sharing.as_ref().map(|sharing| {
        let live = sharing.phase == voice::SharePhase::Live;
        (live, (None, others(&sharing.viewers)))
    });
    let (live, stream) = match (mine, state.watching.as_slice()) {
        (Some(mine), _) => mine,
        (None, [watching]) => {
            let stream = (Some(watching.user.as_str()), others(&watching.viewers));
            (!watching.opening, stream)
        }
        _ => return None,
    };
    live.then_some(stream)
}

impl Application {
    pub(super) fn request_join_voice(&mut self, id: String) -> Vec<Effect> {
        if !self.state.can_join_voice(&id) {
            return vec![];
        }
        self.state.pending_camera = None;
        self.join_or_switch(id)
    }

    fn join_or_switch(&mut self, id: String) -> Vec<Effect> {
        if self.state.voice.active() {
            if self.state.voice.room.as_ref() != Some(&id) {
                self.state.switch_voice = Some(id);
            }
            vec![]
        } else {
            self.voice_command(voice::Command::Join(id))
        }
    }

    /// Joins a room's call and, once it is connected, turns the camera on,
    /// as Discord's video call button does; in a call already, only the
    /// camera goes on.
    pub(super) fn request_video_call(&mut self, id: String) -> Vec<Effect> {
        if !self.state.can_join_voice(&id) {
            return vec![];
        }
        if self.state.voice.active() && self.state.voice.room.as_ref() == Some(&id) {
            if self.state.voice.camera_phase == voice::CameraPhase::Off {
                return self.voice_command(voice::Command::Video(true));
            }
            return vec![];
        }
        self.state.pending_camera = Some(id.clone());
        self.join_or_switch(id)
    }

    /// Turns the camera on for the call [`AppState::pending_camera`] waits
    /// for, once it connects.
    pub(super) fn film_when_connected(&mut self) -> Vec<Effect> {
        let voice = &self.state.voice;
        let ready = self.state.pending_camera.as_ref().is_some_and(|room| {
            voice.phase == Phase::Connected && voice.room.as_ref() == Some(room)
        });
        if ready {
            self.state.pending_camera = None;
            return self.voice_command(voice::Command::Video(true));
        }
        vec![]
    }

    pub(super) fn accept_call(&mut self, id: String) -> Vec<Effect> {
        if !self.state.can_join_voice(&id) {
            return vec![];
        }
        // What's on screen stays, as in Discord's client: the call shows in
        // the voice dock, and the DM opens from there or from its row.
        let mut effects = vec![];
        if self.state.voice.room.as_ref() != Some(&id) || !self.state.voice.active() {
            if self.state.voice.active() {
                effects.extend(self.voice_command(voice::Command::Leave));
            }
            effects.extend(self.voice_command(voice::Command::Join(id)));
        }
        effects
    }

    pub(super) fn confirm_voice_switch(&mut self) -> Vec<Effect> {
        let Some(id) = self.state.switch_voice.take() else {
            return vec![];
        };
        // Leaving clears both requests. Keep the camera request only for
        // the call the user confirms they want to join.
        let camera = self.state.pending_camera.take().filter(|room| room == &id);
        if !self.state.can_join_voice(&id) {
            self.state.pending_watch = None;
            return vec![];
        }
        let watch = self.state.pending_watch.take();
        let mut effects = if self.state.voice.active() {
            self.voice_command(voice::Command::Leave)
        } else {
            vec![]
        };
        self.state.pending_watch = watch;
        self.state.pending_camera = camera;
        effects.extend(self.voice_command(voice::Command::Join(id)));
        effects.extend(self.watch_when_connected());
        effects.extend(self.film_when_connected());
        effects
    }

    /// Someone in a voice channel's list was clicked: shows the channel,
    /// and watches them if they share their screen. Watching from outside
    /// the call joins it once asked, as [`AppState::switch_voice`] does, and
    /// [`Self::watch_when_connected`] then watches.
    pub(super) fn show_voice_person(&mut self, room: String, user: String) -> Vec<Effect> {
        let voice = &self.state.voice;
        let here = voice.active() && voice.room.as_ref() == Some(&room);
        let call = voice
            .participants
            .iter()
            .find(|person| here && person.id == user);
        let listed = self
            .state
            .rooms
            .iter()
            .find(|listed| listed.id == room)
            .and_then(|listed| listed.people.iter().find(|person| person.id == user));
        let me = call.is_some_and(|person| person.local)
            || self.state.discord_user.as_ref() == Some(&user);
        let streaming = call.is_some_and(|person| person.streaming)
            || listed.is_some_and(|person| person.streaming);
        let mut effects = self.dispatch(Action::Open(room.clone()));
        if me || !streaming || self.state.selected.as_ref() != Some(&room) {
            return effects;
        }
        if here {
            self.state.pending_watch = Some((room, user));
            effects.extend(self.watch_when_connected());
        } else if self.state.can_join_voice(&room) {
            self.state.pending_camera = None;
            self.state.switch_voice = Some(room.clone());
            self.state.pending_watch = Some((room, user));
        }
        effects
    }

    /// Watches the stream [`AppState::pending_watch`] waits for, once its
    /// call is connected and they show sharing in it.
    pub(super) fn watch_when_connected(&mut self) -> Vec<Effect> {
        let voice = &self.state.voice;
        let ready = self
            .state
            .pending_watch
            .as_ref()
            .is_some_and(|(room, user)| {
                voice.phase == Phase::Connected
                    && voice.room.as_ref() == Some(room)
                    && voice
                        .participants
                        .iter()
                        .any(|person| &person.id == user && person.streaming)
            });
        match self.state.pending_watch.take_if(|_| ready) {
            Some((_, user)) => self.watch(user, false),
            None => vec![],
        }
    }

    /// Watches `user`'s stream as Discord's client does (`STREAM_WATCH`'s
    /// `allowMultiple`): while none or one other is watched, in place of
    /// it; `alongside` those watched, or while two or more are, beside
    /// them.
    pub(super) fn watch(&mut self, user: String, alongside: bool) -> Vec<Effect> {
        let watching = &self.state.voice.watching;
        let mut commands: Vec<voice::Command> = if alongside || watching.len() >= 2 {
            Vec::new()
        } else {
            watching
                .iter()
                .filter(|watching| watching.user != user)
                .map(|watching| voice::Command::StopWatching(watching.user.clone()))
                .collect()
        };
        commands.push(voice::Command::Watch(user));
        commands
            .into_iter()
            .flat_map(|command| self.voice_command(command))
            .collect()
    }

    /// The person leaves the call, by its button or a plugin's
    /// `voice.leave`, as Discord's `disconnect()`: the plugins with
    /// `voice_pre_leave` are asked first, and it closes once they answered.
    pub(super) fn leave_voice(&mut self) -> Vec<Effect> {
        #[cfg(feature = "plugins")]
        if let Some(effects) = self.plugins_hold_leave() {
            return effects;
        }
        self.voice_command(voice::Command::Leave)
    }

    /// A call command, with the sound of muting or deafening in a call.
    pub(super) fn voice_command(&mut self, command: voice::Command) -> Vec<Effect> {
        let connected = self.state.voice.phase == Phase::Connected;
        let sound = match &command {
            _ if !connected => None,
            voice::Command::Deafen(true) | voice::Command::DeafenUnmuted => Some(Sound::Deafen),
            // Unmuting undeafens too.
            voice::Command::Deafen(false) | voice::Command::Mute(false)
                if self.state.voice.deafened =>
            {
                Some(Sound::Undeafen)
            }
            voice::Command::Mute(true) => Some(Sound::Mute),
            voice::Command::Mute(false) => Some(Sound::Unmute),
            _ => None,
        };
        let mut effects = self.voice_command_quietly(command);
        effects.extend(sound.map(Effect::Sound));
        effects
    }

    pub(super) fn voice_command_quietly(&mut self, command: voice::Command) -> Vec<Effect> {
        if matches!(command, voice::Command::Leave) {
            self.state.switch_voice = None;
            self.state.pending_watch = None;
            self.state.pending_camera = None;
        }
        if !self.state.preview {
            return vec![Effect::Backend(Command::Voice(command))];
        }
        let before = self.state.voice.clone();
        match command {
            voice::Command::Join(id) => {
                if let Some(room) = self
                    .state
                    .rooms
                    .iter()
                    .find(|room| room.id == id && room.voice)
                {
                    self.state.voice = voice::State {
                        phase: Phase::Connected,
                        room: Some(id),
                        name: room.name.clone(),
                        participants: vec![voice::Participant {
                            id: "preview-you".into(),
                            user: "You".into(),
                            person: "preview-you".into(),
                            local: true,
                            muted: true,
                            deafened: false,
                            server_muted: false,
                            speaking_blocked: false,
                            server_deafened: false,
                            speaking: false,
                            connected: true,
                            problem: None,
                            avatar: None,
                            streaming: false,
                            video: None,
                        }],
                        can_film: true,
                        ..self.preview_voice()
                    };
                }
            }
            voice::Command::Leave => {
                let filming = self.state.voice.camera_phase != voice::CameraPhase::Off;
                self.state.voice = self.preview_voice();
                if filming {
                    let mut effects = call_sounds(&before, &self.state.voice);
                    effects.push(Effect::PreviewCamera(None));
                    return effects;
                }
            }
            voice::Command::Video(on) if self.state.voice.active() => {
                let feed = on.then(crate::picture::Feed::new);
                for person in &mut self.state.voice.participants {
                    if person.local {
                        person.video.clone_from(&feed);
                    }
                }
                self.state.voice.camera_phase = if on {
                    voice::CameraPhase::On
                } else {
                    voice::CameraPhase::Off
                };
                let camera = self.state.voice.camera.clone();
                let mut effects = call_sounds(&before, &self.state.voice);
                effects.push(Effect::PreviewCamera(feed.map(|feed| (camera, feed))));
                return effects;
            }
            voice::Command::Devices => return vec![Effect::ListDevices],
            voice::Command::Microphone(id) => self.state.voice.microphone = Some(id),
            voice::Command::Speaker(id) => self.state.voice.speaker = Some(id),
            voice::Command::Camera(id) => self.state.voice.camera = Some(id),
            voice::Command::StreamAudio(audio) => self.state.voice.share_audio(audio),
            voice::Command::Mute(muted) => {
                if !muted {
                    self.state.voice.deafened = false;
                }
                self.state.voice.muted = muted;
                self.state.voice.unmute_on_undeafen = false;
            }
            voice::Command::Deafen(false) => {
                let voice = &mut self.state.voice;
                voice.deafened = false;
                // The user's own mute is as it was before deafening.
                if std::mem::take(&mut voice.unmute_on_undeafen) {
                    voice.muted = false;
                }
            }
            command @ (voice::Command::Deafen(true) | voice::Command::DeafenUnmuted) => {
                let voice = &mut self.state.voice;
                voice.unmute_on_undeafen |=
                    !voice.muted || matches!(command, voice::Command::DeafenUnmuted);
                voice.deafened = true;
                voice.muted = true;
            }
            _ => {}
        }
        for participant in &mut self.state.voice.participants {
            participant.muted = self.state.voice.muted;
        }
        call_sounds(&before, &self.state.voice)
    }
}
