//! Gabbro's icon in the system tray, which keeps Gabbro running with its window
//! closed: a StatusNotifierItem on Linux, on the session bus Gabbro is given,
//! and a notification-area icon on Windows. Clicking it opens the window; its
//! menu opens Gabbro, leaves a call, checks for updates, restarts and quits.

use std::cell::Cell;

use crate::icon::Artwork;
use yapfast_iced::TrayVoice;

/// The xdg-activation token of the tray click or Open Gabbro that is
/// opening the window, which lets a Wayland window come to the front.
#[cfg(target_os = "linux")]
static TOKEN: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// The token of the tray click that asked for the window, once.
pub fn take_activation_token() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        TOKEN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// What the tray asks for, or says, handed to the [`Chosen`] the tray was
/// started with, from the tray's own thread or window procedure: each window
/// toolkit takes it onto its event loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Open,
    Disconnect,
    CheckForUpdates,
    Restart,
    Quit,
    /// The Windows menu's, as Discord's: the microphone and the sound off or
    /// on again, the Voice & Video settings, and who Discord thanks.
    Mute,
    Deafen,
    VoiceSettings,
    Acknowledgements,
    /// A tray came or went, which decides what closing the window does.
    Available,
}

/// What the icon and its menu show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// A mention or a DM waits unread: outside a call the icon has a dot.
    pub unread: bool,
    /// In a call: the menu offers Disconnect.
    pub call: bool,
    pub voice: TrayVoice,
}

#[cfg(any(target_os = "linux", windows))]
impl Shown {
    fn icon_index(self) -> usize {
        match self.voice {
            TrayVoice::Disconnected => usize::from(self.unread),
            TrayVoice::Idle => 2,
            TrayVoice::Speaking => 3,
            TrayVoice::Muted => 4,
            TrayVoice::Deafened => 5,
        }
    }
}

#[cfg(any(target_os = "linux", windows))]
const ICON_STATES: [(TrayVoice, bool); 6] = [
    (TrayVoice::Disconnected, false),
    (TrayVoice::Disconnected, true),
    (TrayVoice::Idle, false),
    (TrayVoice::Speaking, false),
    (TrayVoice::Muted, false),
    (TrayVoice::Deafened, false),
];

/// Where the tray's choices go. It runs off the window's event loop, so it
/// only hands the choice on.
pub type Chosen = std::sync::Arc<dyn Fn(Choice) + Send + Sync>;

pub struct Tray {
    platform: platform::Tray,
    shown: Cell<Shown>,
}

impl Tray {
    /// Puts Gabbro's icon in the tray. `chosen` is handed what the person
    /// picked. `None` where there's no tray to use. On Windows it starts on
    /// the window's thread, whose message loop runs the icon's window.
    pub fn start(chosen: Chosen, artwork: &Artwork) -> Option<Self> {
        let platform = platform::Tray::start(chosen, artwork)?;
        Some(Self {
            platform,
            shown: Cell::new(Shown::default()),
        })
    }

    /// Whether a tray shows the icon now, so the window can close into it.
    pub fn available(&self) -> bool {
        self.platform.available()
    }

    /// Shows the unread dot, voice state and the call's Disconnect, telling the tray only
    /// when they change.
    pub fn show(&self, shown: Shown) {
        if self.shown.replace(shown) != shown {
            self.platform.show(shown);
        }
    }

    pub fn set_icon(&self, artwork: &Artwork) {
        self.platform.set_icon(artwork);
    }
}

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(not(any(target_os = "linux", windows)))]
use none as platform;
#[cfg(windows)]
use windows as platform;

#[cfg(target_os = "linux")]
mod linux {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    };

    use ksni::{MenuItem, menu::StandardItem};
    use yapfast_core::i18n::tr;

    use super::{Artwork, Choice, Shown};

    /// The tray's sizes of the icon; the tray scales the nearest.
    const SIZES: [u32; 2] = [32, 64];

    enum Update {
        Shown(Shown),
        Icons([Vec<ksni::Icon>; 6]),
    }

    pub struct Tray {
        updates: mpsc::Sender<Update>,
        /// Registered with a running StatusNotifierWatcher.
        online: Arc<AtomicBool>,
    }

    impl Tray {
        pub fn start(chosen: super::Chosen, artwork: &Artwork) -> Option<Self> {
            let online = Arc::new(AtomicBool::new(false));
            let item = Item {
                shown: Shown::default(),
                icons: icons(artwork),
                chosen,
                online: online.clone(),
            };
            let (updates, shown) = mpsc::channel();
            // Registering waits on the bus, and so does each update.
            let started = std::thread::Builder::new()
                .name("yapfast-tray".into())
                .spawn(move || run(item, shown));
            if let Err(error) = started {
                tracing::warn!(%error, "could not start the tray icon");
                return None;
            }
            Some(Self { updates, online })
        }

        pub fn available(&self) -> bool {
            self.online.load(Ordering::Relaxed)
        }

        pub fn show(&self, shown: Shown) {
            let _ = self.updates.send(Update::Shown(shown));
        }

        pub fn set_icon(&self, artwork: &Artwork) {
            let _ = self.updates.send(Update::Icons(icons(artwork)));
        }
    }

    fn icons(artwork: &Artwork) -> [Vec<ksni::Icon>; 6] {
        super::ICON_STATES.map(|(voice, unread)| {
            SIZES
                .into_iter()
                .filter_map(|size| artwork.tray_voice(size, unread, voice))
                .map(|mut icon| {
                    // ARGB, in network byte order.
                    for pixel in icon.pixels.as_chunks_mut::<4>().0 {
                        pixel.rotate_right(1);
                    }
                    ksni::Icon {
                        width: icon.width as i32,
                        height: icon.height as i32,
                        data: icon.pixels,
                    }
                })
                .collect()
        })
    }

    fn run(item: Item, updates: mpsc::Receiver<Update>) {
        use ksni::blocking::TrayMethods;
        let online = item.online.clone();
        let chosen = item.chosen.clone();
        // Until registering says otherwise; it reports a missing watcher.
        online.store(true, Ordering::Relaxed);
        // A tray that starts after Gabbro, or comes back, still gets the icon.
        let handle = match item.assume_sni_available(true).spawn() {
            Ok(handle) => handle,
            Err(error) => {
                online.store(false, Ordering::Relaxed);
                tracing::info!(%error, "no tray icon; closing the window quits Gabbro");
                return;
            }
        };
        if online.load(Ordering::Relaxed) {
            tracing::info!("tray icon shown");
            choose(&chosen, Choice::Available);
        }
        for update in updates {
            handle.update(|item| match update {
                Update::Shown(shown) => item.shown = shown,
                Update::Icons(icons) => item.icons = icons,
            });
        }
        handle.shutdown().wait();
    }

    struct Item {
        shown: Shown,
        /// Cached icons for each microphone and unread state.
        icons: [Vec<ksni::Icon>; 6],
        chosen: super::Chosen,
        online: Arc<AtomicBool>,
    }

    fn choose(chosen: &super::Chosen, choice: Choice) {
        // KDE Plasma sends a click on the icon or a menu item its
        // xdg-activation token just before the click, and ksni hands it to
        // the click. Most other trays, such as Waybar, send none.
        if choice == Choice::Open {
            *super::TOKEN
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                ksni::current_xdg_activation_token();
        }
        chosen(choice);
    }

    impl ksni::Tray for Item {
        fn id(&self) -> String {
            "yapfast".into()
        }

        fn title(&self) -> String {
            "Gabbro".into()
        }

        fn category(&self) -> ksni::Category {
            ksni::Category::Communications
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            self.icons[self.shown.icon_index()].clone()
        }

        fn tool_tip(&self) -> ksni::ToolTip {
            ksni::ToolTip {
                title: "Gabbro".into(),
                description: if self.shown.unread {
                    tr("Unread messages").into()
                } else {
                    String::new()
                },
                ..Default::default()
            }
        }

        fn activate(&mut self, _x: i32, _y: i32) {
            choose(&self.chosen, Choice::Open);
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            let item = |label: &str, choice| {
                StandardItem {
                    label: label.into(),
                    activate: Box::new(move |item: &mut Self| choose(&item.chosen, choice)),
                    ..Default::default()
                }
                .into()
            };
            let mut menu = vec![item(tr("Open Gabbro"), Choice::Open)];
            if self.shown.call {
                menu.push(item(tr("Disconnect"), Choice::Disconnect));
            }
            menu.push(MenuItem::Separator);
            menu.push(item(tr("Check for updates"), Choice::CheckForUpdates));
            menu.push(item(tr("Restart Gabbro"), Choice::Restart));
            menu.push(MenuItem::Separator);
            menu.push(item(tr("Quit"), Choice::Quit));
            menu
        }

        fn watcher_online(&self) {
            tracing::info!("tray icon shown");
            self.online.store(true, Ordering::Relaxed);
            choose(&self.chosen, Choice::Available);
        }

        fn watcher_offline(&self, reason: ksni::OfflineReason) -> bool {
            tracing::info!(?reason, "no tray to show the icon");
            self.online.store(false, Ordering::Relaxed);
            choose(&self.chosen, Choice::Available);
            // Wait for it to come back.
            true
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::cell::{Cell, RefCell};

    use windows_sys::{
        Win32::{
            Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
            Graphics::Gdi::{
                BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject,
                HBITMAP,
            },
            System::LibraryLoader::GetModuleHandleW,
            UI::{
                Shell::{
                    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
                    NOTIFY_ICON_MESSAGE, NOTIFYICONDATAW, Shell_NotifyIconW,
                },
                WindowsAndMessaging::{
                    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
                    DestroyWindow, GetCursorPos, GetSystemMetrics, MENUITEMINFOW, MF_CHECKED,
                    MF_GRAYED, MF_SEPARATOR, MF_STRING, MIIM_BITMAP, PostMessageW, RegisterClassW,
                    RegisterWindowMessageW, SM_CXSMICON, SetForegroundWindow, SetMenuItemInfoW,
                    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP,
                    WM_CONTEXTMENU, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_USER, WNDCLASSW,
                    WS_OVERLAPPED,
                },
            },
        },
        w,
    };

    use yapfast_core::i18n::tr;

    use super::{Artwork, Choice, Shown};
    use crate::icon::NativeIcon;

    /// A menu text as the null-terminated UTF-16 the menu API takes.
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// The message the icon sends the hidden window with what happened to it.
    const ICON_MESSAGE: u32 = WM_APP + 1;
    /// Keyboard selection, which the shell sends as `NIN_SELECT` and `NIN_KEYSELECT`.
    const NIN_SELECT: u32 = WM_USER;
    const NIN_KEYSELECT: u32 = WM_USER + 1;
    const OPEN: usize = 1;
    const MUTE: usize = 2;
    const DEAFEN: usize = 3;
    const VOICE_SETTINGS: usize = 4;
    const CHECK_FOR_UPDATES: usize = 5;
    const ACKNOWLEDGEMENTS: usize = 6;
    const QUIT: usize = 7;

    thread_local! {
        /// What the hidden window's procedure needs: the tray runs on the UI
        /// thread, whose message loop winit runs.
        static ICON: RefCell<Option<Icon>> = const { RefCell::new(None) };
        static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    }

    struct Icon {
        data: NOTIFYICONDATAW,
        /// The notification area shows it.
        added: bool,
        /// Cached icons for each microphone and unread state.
        icons: [NativeIcon; 6],
        shown: Shown,
        chosen: super::Chosen,
    }

    pub struct Tray {
        window: HWND,
    }

    impl Tray {
        pub fn start(chosen: super::Chosen, artwork: &Artwork) -> Option<Self> {
            let icons = icons(artwork).or_else(|| icons(&Artwork::Default))?;
            // SAFETY: plain Win32 calls on the UI thread; every pointer passed
            // lives across the call, and the window and icons are released in
            // `drop`.
            unsafe {
                let instance = GetModuleHandleW(std::ptr::null());
                let class = WNDCLASSW {
                    lpfnWndProc: Some(procedure),
                    hInstance: instance,
                    lpszClassName: w!("GabbroTray"),
                    ..std::mem::zeroed()
                };
                RegisterClassW(&class);
                // A hidden top-level window rather than a message-only one,
                // which wouldn't hear that Explorer restarted.
                let window = CreateWindowExW(
                    0,
                    w!("GabbroTray"),
                    w!("Gabbro"),
                    WS_OVERLAPPED,
                    0,
                    0,
                    0,
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    instance,
                    std::ptr::null(),
                );
                if window.is_null() {
                    tracing::warn!("could not make the tray icon's window");
                    return None;
                }
                TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
                let mut data = NOTIFYICONDATAW {
                    cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: window,
                    uID: 1,
                    uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                    uCallbackMessage: ICON_MESSAGE,
                    hIcon: icons[0].0,
                    ..std::mem::zeroed()
                };
                for (place, unit) in data.szTip.iter_mut().zip("Gabbro".encode_utf16()) {
                    *place = unit;
                }
                let added = notify(NIM_ADD, &data);
                if !added {
                    tracing::info!("no notification area; closing the window quits Gabbro");
                }
                ICON.set(Some(Icon {
                    data,
                    added,
                    icons,
                    shown: Shown::default(),
                    chosen,
                }));
                Some(Self { window })
            }
        }

        pub fn available(&self) -> bool {
            ICON.with_borrow(|icon| icon.as_ref().is_some_and(|icon| icon.added))
        }

        pub fn show(&self, shown: Shown) {
            let data = ICON.with_borrow_mut(|icon| {
                let icon = icon.as_mut()?;
                let changed = icon.shown.icon_index() != shown.icon_index();
                icon.shown = shown;
                if !changed {
                    return None;
                }
                icon.data.hIcon = icon.icons[shown.icon_index()].0;
                Some(icon.data)
            });
            if let Some(data) = data {
                notify(NIM_MODIFY, &data);
            }
        }

        pub fn set_icon(&self, artwork: &Artwork) {
            let Some(icons) = icons(artwork) else {
                return;
            };
            let update = ICON.with_borrow_mut(|icon| {
                let icon = icon.as_mut()?;
                icon.data.hIcon = icons[icon.shown.icon_index()].0;
                let previous = std::mem::replace(&mut icon.icons, icons);
                Some((icon.data, previous))
            });
            if let Some((data, previous)) = update {
                notify(NIM_MODIFY, &data);
                drop(previous);
            }
        }
    }

    impl Drop for Tray {
        fn drop(&mut self) {
            if let Some(icon) = ICON.take() {
                notify(NIM_DELETE, &icon.data);
            }
            // SAFETY: the window is this tray's, on this thread.
            unsafe { DestroyWindow(self.window) };
        }
    }

    /// Tells the notification area about the icon. Not while `ICON` is
    /// borrowed: waiting on Explorer, the thread can run the window procedure.
    fn notify(message: NOTIFY_ICON_MESSAGE, data: &NOTIFYICONDATAW) -> bool {
        // SAFETY: the data names this tray's live window and icon.
        unsafe { Shell_NotifyIconW(message, data) != 0 }
    }

    fn icons(artwork: &Artwork) -> Option<[NativeIcon; 6]> {
        // SAFETY: the metric has no pointer arguments and is a system icon size.
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 256) as u32;
        let mut icons = Vec::with_capacity(super::ICON_STATES.len());
        for (voice, unread) in super::ICON_STATES {
            icons.push(NativeIcon::from_rgba(
                artwork.tray_voice(size, unread, voice)?,
            )?);
        }
        icons.try_into().ok()
    }

    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == ICON_MESSAGE {
            match lparam as u32 {
                WM_LBUTTONUP | NIN_SELECT | NIN_KEYSELECT => choose(Choice::Open),
                WM_RBUTTONUP | WM_CONTEXTMENU => menu(window),
                _ => {}
            }
            return 0;
        }
        // Explorer started again, with an empty notification area.
        if message == TASKBAR_CREATED.get() && message != 0 {
            if let Some(data) = ICON.with_borrow(|icon| icon.as_ref().map(|icon| icon.data)) {
                let added = notify(NIM_ADD, &data);
                ICON.with_borrow_mut(|icon| {
                    if let Some(icon) = icon {
                        icon.added = added;
                    }
                });
            }
            choose(Choice::Available);
            return 0;
        }
        // SAFETY: the default for every other message.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    fn choose(choice: Choice) {
        // Not while `ICON` is borrowed: the choice may come back to it.
        if let Some(chosen) = ICON.with_borrow(|icon| icon.as_ref().map(|icon| icon.chosen.clone()))
        {
            chosen(choice);
        }
    }

    /// The icon's menu, at the pointer.
    fn menu(window: HWND) {
        let shown =
            ICON.with_borrow(|icon| icon.as_ref().map(|icon| icon.shown).unwrap_or_default());
        // the app's icon beside its name, which the menu starts with.
        // SAFETY: the metric has no pointer arguments and is a system icon size.
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 256) as u32;
        let picture = Artwork::Default
            .tray_voice(size, false, yapfast_iced::TrayVoice::Disconnected)
            .and_then(menu_picture);
        // SAFETY: the menu is made, shown and destroyed here, for a window of
        // this thread.
        let picked = unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            let add = |id: usize, words: &str, flags| {
                AppendMenuW(menu, MF_STRING | flags, id, wide(words).as_ptr());
            };
            let line = || {
                AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            };
            add(OPEN, "Gabbro", MF_GRAYED);
            if let Some(picture) = picture {
                SetMenuItemInfoW(
                    menu,
                    OPEN as u32,
                    0,
                    &MENUITEMINFOW {
                        cbSize: size_of::<MENUITEMINFOW>() as u32,
                        fMask: MIIM_BITMAP,
                        hbmpItem: picture,
                        ..std::mem::zeroed()
                    },
                );
            }
            line();
            if shown.call {
                let on = |on: bool| if on { MF_CHECKED } else { 0 };
                let deafened = shown.voice == yapfast_iced::TrayVoice::Deafened;
                let muted = deafened || shown.voice == yapfast_iced::TrayVoice::Muted;
                add(MUTE, tr("Mute"), on(muted));
                add(DEAFEN, tr("Deafen"), on(deafened));
                add(VOICE_SETTINGS, "Voice / Video Settings", 0);
                line();
            }
            add(CHECK_FOR_UPDATES, "Check for Updates...", 0);
            add(ACKNOWLEDGEMENTS, "Acknowledgements", 0);
            line();
            add(QUIT, "Quit Gabbro", 0);
            let mut at = POINT { x: 0, y: 0 };
            GetCursorPos(&mut at);
            // Without this the menu stays open when clicking elsewhere.
            SetForegroundWindow(window);
            let picked = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                at.x,
                at.y,
                0,
                window,
                std::ptr::null(),
            );
            PostMessageW(window, WM_NULL, 0, 0);
            DestroyMenu(menu);
            if let Some(picture) = picture {
                DeleteObject(picture);
            }
            picked as usize
        };
        match picked {
            MUTE => choose(Choice::Mute),
            DEAFEN => choose(Choice::Deafen),
            VOICE_SETTINGS => choose(Choice::VoiceSettings),
            CHECK_FOR_UPDATES => choose(Choice::CheckForUpdates),
            ACKNOWLEDGEMENTS => choose(Choice::Acknowledgements),
            QUIT => choose(Choice::Quit),
            _ => {}
        }
    }

    /// A picture as the 32-bit bitmap a menu item draws, premultiplied.
    fn menu_picture(image: crate::icon::Rgba) -> Option<HBITMAP> {
        let header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: image.width as i32,
                // From the top down.
                biHeight: -(image.height as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        // SAFETY: the bitmap's memory is as large as the header says, four
        // bytes a pixel, and written before anything draws it.
        unsafe {
            let bitmap = CreateDIBSection(
                std::ptr::null_mut(),
                &header,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            if bitmap.is_null() || bits.is_null() {
                return None;
            }
            let onto = std::slice::from_raw_parts_mut(bits.cast::<u8>(), image.pixels.len());
            for (onto, pixel) in onto
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(image.pixels.as_chunks::<4>().0)
            {
                let [red, green, blue, alpha] = pixel.map(u32::from);
                let part = |channel: u32| (channel * alpha / 255) as u8;
                *onto = [part(blue), part(green), part(red), pixel[3]];
            }
            Some(bitmap)
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod none {
    use super::{Artwork, Choice, Shown};

    pub struct Tray;

    impl Tray {
        pub fn start(_: super::Chosen, _: &Artwork) -> Option<Self> {
            None
        }

        pub fn available(&self) -> bool {
            false
        }

        pub fn show(&self, _: Shown) {}

        pub fn set_icon(&self, _: &Artwork) {}
    }
}

#[cfg(test)]
mod tests {
    /// Windows shows the app's pictures, a different one for each state,
    /// at any size its tray asks for.
    #[cfg(windows)]
    #[test]
    fn each_state_has_discords_icon() {
        use super::{Artwork, ICON_STATES};
        for size in [16, 18, 20, 24, 32, 64, 96] {
            let icons = ICON_STATES.map(|(voice, unread)| {
                let icon = Artwork::Default.tray_voice(size, unread, voice).unwrap();
                assert_eq!((icon.width, icon.height), (size, size));
                icon.pixels
            });
            for (index, icon) in icons.iter().enumerate() {
                assert!(icon.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 255));
                assert!(!icons[..index].contains(icon));
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn call_icons_replace_the_logo_until_disconnected() {
        use super::{Artwork, ICON_STATES, Shown, TrayVoice};
        for (index, (voice, unread)) in ICON_STATES.into_iter().enumerate() {
            assert_eq!(
                Shown {
                    voice,
                    unread,
                    call: voice != TrayVoice::Disconnected
                }
                .icon_index(),
                index
            );
            if voice != TrayVoice::Disconnected {
                assert_eq!(
                    Shown {
                        voice,
                        unread: true,
                        call: true
                    }
                    .icon_index(),
                    index
                );
            }
        }
        for size in [16, 32, 64] {
            let artwork = Artwork::Default;
            let icon = |voice, unread| artwork.tray_voice(size, unread, voice).unwrap();
            let idle = icon(TrayVoice::Idle, false);
            let speaking = icon(TrayVoice::Speaking, false);
            let muted = icon(TrayVoice::Muted, false);
            let deafened = icon(TrayVoice::Deafened, false);
            let center = ((size / 2 * size + size / 2) * 4) as usize;
            assert!((1..100).contains(&idle.pixels[center + 3]));
            assert_eq!(
                &speaking.pixels[center..center + 4],
                &[0x43, 0xb5, 0x81, 255]
            );
            assert_ne!(muted.pixels, deafened.pixels);
            for (voice, image) in [
                (TrayVoice::Idle, idle),
                (TrayVoice::Speaking, speaking),
                (TrayVoice::Muted, muted),
                (TrayVoice::Deafened, deafened),
            ] {
                assert_eq!(image.pixels, icon(voice, true).pixels);
                assert!(
                    !image
                        .pixels
                        .as_chunks::<4>()
                        .0
                        .contains(&[0xff, 0xbf, 0x47, 255])
                );
                if matches!(voice, TrayVoice::Muted | TrayVoice::Deafened) {
                    assert!(
                        image
                            .pixels
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .any(|pixel| pixel[0] == 0xf0 && pixel[1] == 0x54 && pixel[2] == 0x5e)
                    );
                    assert!(
                        image
                            .pixels
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .any(|pixel| pixel[..3] == [255, 255, 255] && pixel[3] > 0)
                    );
                }
            }
            assert_eq!(
                icon(TrayVoice::Disconnected, true).pixels,
                artwork.tray(size, true).unwrap().pixels
            );
        }
    }

    #[test]
    fn the_logo_is_marigold_and_unread_adds_a_red_dot() {
        let plain = super::Artwork::Default.tray(32, false).unwrap();
        let unread = super::Artwork::Default.tray(32, true).unwrap();
        assert_eq!((plain.width, plain.height), (32, 32));
        let marigold = |pixel: &[u8]| pixel == [0xff, 0xbf, 0x47, 255];
        let red = |pixel: &[u8]| pixel == [0xf0, 0x54, 0x5e, 255];
        assert!(
            plain
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| marigold(pixel))
        );
        assert!(
            !plain
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| red(pixel))
        );
        assert!(
            unread
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| marigold(pixel))
        );
        // The dot is in the bottom-right corner.
        let corner = (24 * 32 + 24) * 4;
        assert!(red(&unread.pixels[corner..corner + 4]));
    }
}
