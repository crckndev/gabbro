//! The small window while Gabbro starts, as Discord's: its logo turning over
//! what it's doing, and how far an update has got. It's a plain Win32 window
//! on a thread of its own, drawn in memory, so it's up before anything else
//! loads and costs nothing once the real one shows ([`Splash::close`]).
//! Discord's measures: 300 by 300, the picture 200 across.

#[cfg(windows)]
pub use windows::Splash;

/// Elsewhere there's none.
#[cfg(not(windows))]
pub struct Splash;

#[cfg(not(windows))]
impl Splash {
    pub fn open() -> Option<Self> {
        None
    }

    pub fn say(&self, _: String, _: Option<f32>) {}

    pub fn close(&self) {}
}

#[cfg(windows)]
mod windows {
    use std::{
        sync::{
            Arc, Mutex, PoisonError,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    };

    use image::AnimationDecoder as _;
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::DwmSetWindowAttribute,
            Gdi::{
                ANTIALIASED_QUALITY, AddFontMemResourceEx, BI_RGB, BITMAPINFO, BITMAPINFOHEADER,
                BitBlt, CreateCompatibleDC, CreateDIBSection, CreateFontW, DIB_RGB_COLORS,
                DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject,
                DrawTextW, GdiFlush, GetDC, ReleaseDC, RemoveFontMemResourceEx, SRCCOPY,
                SelectObject, SetBkMode, SetTextColor, TRANSPARENT, ValidateRect,
            },
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::GetDpiForSystem,
            WindowsAndMessaging::{
                CS_DROPSHADOW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
                GetSystemMetrics, HTCAPTION, IDC_ARROW, LoadCursorW, LoadIconW, MSG,
                MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT, RegisterClassW,
                SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, ShowWindow, TranslateMessage, WM_CLOSE,
                WM_ERASEBKGND, WM_NCHITTEST, WM_PAINT, WNDCLASSW, WS_POPUP,
            },
        },
    };

    /// Discord's `--account-grey`.
    const GROUND: [u8; 3] = [0x28, 0x2b, 0x30];
    const SIDE: f32 = 300.0;
    const PICTURE: f32 = 200.0;
    /// The picture's top; the words' middle; the bar's top.
    const PICTURE_TOP: f32 = 24.0;
    const WORDS: f32 = 208.0;
    const BAR_TOP: f32 = 228.0;
    const BAR: (f32, f32) = (180.0, 8.0);
    const WORDS_SIZE: f32 = 16.0;
    const FACE: &str = "Hanken Grotesk";
    const FONT: &[u8] = include_bytes!("../assets/fonts/hanken-grotesk/HankenGrotesk-Medium.ttf");
    const SPIN: &[u8] = include_bytes!("../assets/icons/app/connecting.webp");
    /// It goes by itself if the window never comes.
    const LONGEST: Duration = Duration::from_secs(10 * 60);

    #[derive(Default)]
    struct Shared {
        said: Mutex<(String, Option<f32>)>,
        done: AtomicBool,
    }

    pub struct Splash(Arc<Shared>);

    impl Splash {
        pub fn open() -> Option<Self> {
            let shared = Arc::new(Shared::default());
            let theirs = shared.clone();
            std::thread::Builder::new()
                .name("yapfast-splash".into())
                .spawn(move || {
                    if run(&theirs).is_none() {
                        tracing::warn!("no launch window");
                    }
                })
                .ok()?;
            Some(Self(shared))
        }

        /// What it says under the logo, and how full the bar under that is,
        /// if there's one.
        pub fn say(&self, words: String, done: Option<f32>) {
            *self.0.said.lock().unwrap_or_else(PoisonError::into_inner) = (words, done);
        }

        pub fn close(&self) {
            self.0.done.store(true, Ordering::Relaxed);
        }
    }

    impl Drop for Splash {
        fn drop(&mut self) {
            self.close();
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// The whole window drags it, nothing closes it, and it's painted from
    /// its own loop.
    unsafe extern "system" fn answer(
        window: HWND,
        message: u32,
        wide: WPARAM,
        long: LPARAM,
    ) -> LRESULT {
        match message {
            WM_NCHITTEST => HTCAPTION as LRESULT,
            WM_CLOSE => 0,
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                // SAFETY: Windows gives its own window.
                unsafe { ValidateRect(window, std::ptr::null()) };
                0
            }
            // SAFETY: Windows' own arguments, handed on.
            _ => unsafe { DefWindowProcW(window, message, wide, long) },
        }
    }

    /// The animation's frames at `side` pixels, each with how long it shows,
    /// its colours over the ground.
    fn frames(side: u32) -> Option<impl Iterator<Item = (Vec<u8>, Duration)>> {
        let reader = std::io::Cursor::new(SPIN);
        let decoder = image::codecs::webp::WebPDecoder::new(reader).ok()?;
        Some(decoder.into_frames().map_while(Result::ok).map(move |frame| {
            let shows = Duration::from(frame.delay());
            let small = image::imageops::thumbnail(frame.buffer(), side, side);
            let mut pixels = Vec::with_capacity((side * side * 4) as usize);
            for pixel in small.pixels() {
                let alpha = u32::from(pixel[3]);
                let over = |at: usize| {
                    ((u32::from(pixel[at]) * alpha + u32::from(GROUND[at]) * (255 - alpha)) / 255)
                        as u8
                };
                pixels.extend([over(2), over(1), over(0), 0xff]);
            }
            (pixels, shows)
        }))
    }

    /// A rounded bar's share of the pixel at `x`, `y`, 0 to 1.
    fn inside(x: f32, y: f32, left: f32, top: f32, width: f32, height: f32) -> f32 {
        let radius = height / 2.0;
        if width < height {
            return 0.0;
        }
        let (cx, cy) = (x.clamp(left + radius, left + width - radius), top + radius);
        (radius + 0.5 - (x - cx).hypot(y - cy)).clamp(0.0, 1.0)
    }

    fn run(shared: &Shared) -> Option<()> {
        // SAFETY: every handle made here is used on this thread and let go of
        // below, and every string and place outlives its call.
        unsafe {
            let scale = GetDpiForSystem().max(96) as f32 / 96.0;
            let side = (SIDE * scale).round() as i32;
            let instance = GetModuleHandleW(std::ptr::null());
            let class = wide("GabbroSplash");
            RegisterClassW(&WNDCLASSW {
                style: CS_DROPSHADOW,
                lpfnWndProc: Some(answer),
                hInstance: instance,
                hIcon: LoadIconW(instance, 1 as _),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            });
            let title = wide("Gabbro Updater");
            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                (GetSystemMetrics(SM_CXSCREEN) - side) / 2,
                (GetSystemMetrics(SM_CYSCREEN) - side) / 2,
                side,
                side,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            if window.is_null() {
                return None;
            }
            // Round corners, where Windows 11 has them.
            let round: u32 = 2;
            DwmSetWindowAttribute(window, 33, (&raw const round).cast(), 4);

            let screen = GetDC(window);
            let memory = CreateCompatibleDC(screen);
            let information = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: side,
                    // From the top down.
                    biHeight: -side,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..std::mem::zeroed()
                },
                ..std::mem::zeroed()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(
                memory,
                &information,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            let mut count = 0;
            let loaded = AddFontMemResourceEx(
                FONT.as_ptr().cast(),
                FONT.len() as u32,
                std::ptr::null(),
                &mut count,
            );
            let face = wide(FACE);
            let font = CreateFontW(
                -((WORDS_SIZE * scale).round() as i32),
                0,
                0,
                0,
                500,
                0,
                0,
                0,
                1,
                0,
                0,
                ANTIALIASED_QUALITY as u32,
                0,
                face.as_ptr(),
            );
            if !bitmap.is_null() && !bits.is_null() {
                let old = (SelectObject(memory, bitmap), SelectObject(memory, font));
                SetBkMode(memory, TRANSPARENT as i32);
                SetTextColor(memory, 0x00ff_ffff);
                let pixels =
                    std::slice::from_raw_parts_mut(bits.cast::<u8>(), (side * side * 4) as usize);
                show(shared, window, screen, memory, pixels, side, scale);
                SelectObject(memory, old.0);
                SelectObject(memory, old.1);
            }
            DeleteObject(font);
            DeleteObject(bitmap);
            DeleteDC(memory);
            ReleaseDC(window, screen);
            DestroyWindow(window);
            if !loaded.is_null() {
                RemoveFontMemResourceEx(loaded);
            }
        }
        Some(())
    }

    /// Draws a frame at a time until it's over.
    fn show(
        shared: &Shared,
        window: HWND,
        screen: windows_sys::Win32::Graphics::Gdi::HDC,
        memory: windows_sys::Win32::Graphics::Gdi::HDC,
        pixels: &mut [u8],
        side: i32,
        scale: f32,
    ) {
        let started = Instant::now();
        let logo = (PICTURE * scale).round() as usize;
        let (logo_x, logo_y) = (
            (side as usize - logo) / 2,
            (PICTURE_TOP * scale).round() as usize,
        );
        let stride = side as usize * 4;
        let mut turning = frames(logo as u32);
        let mut due = Instant::now();
        let mut shown = false;
        while !shared.done.load(Ordering::Relaxed) && started.elapsed() < LONGEST {
            let next = match turning.as_mut().and_then(Iterator::next) {
                Some(frame) => Some(frame),
                // Round again.
                None => {
                    turning = frames(logo as u32);
                    turning.as_mut().and_then(Iterator::next)
                }
            };
            for pixel in pixels.as_chunks_mut::<4>().0 {
                *pixel = [GROUND[2], GROUND[1], GROUND[0], 0xff];
            }
            let shows = next.map_or(Duration::from_millis(33), |(frame, shows)| {
                for (row, line) in frame.chunks_exact(logo * 4).enumerate() {
                    let at = (logo_y + row) * stride + logo_x * 4;
                    if let Some(into) = pixels.get_mut(at..at + logo * 4) {
                        into.copy_from_slice(line);
                    }
                }
                shows
            });
            let (words, done) = shared
                .said
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            if let Some(done) = done {
                let (width, height) = (BAR.0 * scale, BAR.1 * scale);
                let (left, top) = ((side as f32 - width) / 2.0, BAR_TOP * scale);
                let full = width * done.clamp(0.0, 1.0);
                for y in top as usize..(top + height) as usize + 1 {
                    for x in left as usize..(left + width) as usize + 1 {
                        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                        let track = inside(px, py, left, top, width, height) * 0.1;
                        let fill = inside(px, py, left, top, full.max(height), height)
                            * f32::from(u8::from(done > 0.0));
                        let at = y * stride + x * 4;
                        // White at a tenth, then Discord's `--grey-3`.
                        for (channel, grey) in [0x8d_u8, 0x7f, 0x73].into_iter().enumerate() {
                            let under = f32::from(pixels[at + channel]);
                            let bar = under + (255.0 - under) * track;
                            pixels[at + channel] = (bar + (f32::from(grey) - bar) * fill) as u8;
                        }
                    }
                }
            }
            let mut area = RECT {
                left: 0,
                top: ((WORDS - 14.0) * scale) as i32,
                right: side,
                bottom: ((WORDS + 14.0) * scale) as i32,
            };
            let text: Vec<u16> = words.encode_utf16().collect();
            // SAFETY: the window, its contexts and the text live through the
            // calls, on the thread they belong to.
            unsafe {
                DrawTextW(
                    memory,
                    text.as_ptr(),
                    text.len() as i32,
                    &mut area,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                GdiFlush();
                BitBlt(screen, 0, 0, side, side, memory, 0, 0, SRCCOPY);
                if !shown {
                    ShowWindow(window, SW_SHOW);
                    BitBlt(screen, 0, 0, side, side, memory, 0, 0, SRCCOPY);
                    shown = true;
                }
                due = (due + shows).max(Instant::now());
                loop {
                    let mut message: MSG = std::mem::zeroed();
                    while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                        TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                    let left = due.saturating_duration_since(Instant::now());
                    if left < Duration::from_millis(1) {
                        break;
                    }
                    MsgWaitForMultipleObjects(
                        0,
                        std::ptr::null(),
                        0,
                        left.as_millis() as u32,
                        QS_ALLINPUT,
                    );
                }
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_animation_has_frames_over_the_ground() {
            let all: Vec<_> = frames(50).expect("the animation").collect();
            assert!(all.len() > 30);
            let (first, shows) = &all[0];
            assert_eq!(first.len(), 50 * 50 * 4);
            assert!(*shows > Duration::ZERO && *shows < Duration::from_secs(1));
            assert_eq!(first[..4], [GROUND[2], GROUND[1], GROUND[0], 0xff]);
            assert!(all.iter().any(|(frame, _)| frame != first));
        }
    }
}
