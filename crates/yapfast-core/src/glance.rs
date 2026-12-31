//! What there is to share, for the share popup: the screens, windows and
//! cameras by name, each window's icon, and a small picture of each screen
//! and window, new ones for as long as the popup is open.
//!
//! On Windows the pictures stay on the graphics card until they're small
//! ([`crate::card`]), and the system gives one no more often than they're
//! asked for: a dozen windows' cost next to nothing, beside a game too.
//! Elsewhere, and for what the card can't take, libwebrtc takes them.

use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use livekit::webrtc::{
    desktop_capturer::{
        CaptureSource, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions,
    },
    video_frame::VideoBuffer as _,
};

use crate::stream_worker::{self, Report, Shareable, Source};

/// Between two looks for cameras, which take longer than the rest.
const CAMERAS_EVERY: Duration = Duration::from_secs(5);
/// Between two pictures of what libwebrtc has to take, each from the start.
const SLOW_EVERY: Duration = Duration::from_secs(5);
/// How long the first list waits for its pictures, so both show at once.
const TOGETHER: Duration = Duration::from_millis(600);

/// What the popup shows, in the window's own pixels.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Looks {
    /// The box each picture is shown whole in.
    pub(crate) picture: (u32, u32),
    /// How wide a window's icon is.
    pub(crate) icon: u32,
    /// Between two looks.
    pub(crate) every: Duration,
}

/// Lists what there is to share, with pictures, until told to stop.
pub(crate) fn watch(looks: Looks, stop: &AtomicBool, report: &mut dyn FnMut(Report)) {
    let stopped = || stop.load(Ordering::Relaxed);
    let mut lister = Lister::default();
    let mut pictures = Pictures::new(looks);
    let mut icons = Icons::default();
    let mut shown = None;
    while !stopped() {
        let beat = Instant::now();
        let first = shown.is_none();
        let listed = lister.list(!first);
        let after = beat.elapsed();
        pictures.keep(&listed);
        let mut taken = Vec::new();
        let mut awaited = pictures.take(&mut taken);
        while first && awaited && beat.elapsed() < TOGETHER && !stopped() {
            std::thread::sleep(Duration::from_millis(8));
            awaited = pictures.take(&mut taken);
        }
        if first {
            tracing::debug!(count = listed.len(), listed = ?after, pictured = ?beat.elapsed(), "listed what there is to share");
        }
        if shown.as_ref() != Some(&listed) {
            report(Report::Shareable(listed.clone()));
            icons.keep(&listed, looks.icon, report);
            shown = Some(listed);
        }
        taken.drain(..).for_each(&mut *report);
        // The first list goes without the cameras, which come right after.
        if first {
            continue;
        }
        pictures.slow(stop, report);
        while beat.elapsed() < looks.every && !stopped() {
            std::thread::sleep(Duration::from_millis(if awaited { 15 } else { 50 }));
            if awaited {
                awaited = pictures.take(&mut taken);
                taken.drain(..).for_each(&mut *report);
            }
        }
    }
}

/// Lists screens, windows and cameras, over and over.
#[derive(Default)]
struct Lister {
    screens: Option<DesktopCapturer>,
    windows: Option<DesktopCapturer>,
    /// The screens and windows as they were last.
    last: Vec<Shareable>,
    cameras: Vec<Shareable>,
    looked: Option<Instant>,
}

/// Whether a window is still there to share.
fn standing(window: u64) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{IsIconic, IsWindowVisible},
        };
        let window = HWND(window as usize as *mut _);
        // SAFETY: the system checks the handle.
        unsafe { IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() }
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        false
    }
}

impl Lister {
    /// What there is now; the `cameras` as they were unless it's time to
    /// look at them again.
    fn list(&mut self, cameras: bool) -> Vec<Shareable> {
        let mut listed = stream_worker::screens_and_windows(|kind| {
            let kept = match kind {
                DesktopCaptureSourceType::Window => &mut self.windows,
                _ => &mut self.screens,
            };
            if kept.is_none() {
                *kept = DesktopCapturer::new(DesktopCapturerOptions::new(kind));
            }
            kept.as_ref().map_or_else(
                Vec::<CaptureSource>::new,
                livekit::webrtc::desktop_capturer::DesktopCapturer::get_source_list,
            )
        });
        // libwebrtc leaves out a window too busy to answer it at once, as a
        // game loading is: it stays where it was.
        for (at, was) in self.last.iter().enumerate() {
            if let Source::Window(id) = was.source
                && !listed.iter().any(|listed| listed.source == was.source)
                && standing(id)
            {
                listed.insert(at.min(listed.len()), was.clone());
            }
        }
        self.last.clone_from(&listed);
        if cameras && self.looked.is_none_or(|at| at.elapsed() >= CAMERAS_EVERY) {
            self.cameras = stream_worker::cameras();
            self.looked = Some(Instant::now());
        }
        listed.extend(self.cameras.iter().cloned());
        listed
    }
}

/// The size a picture of `from` takes to be shown whole in a box of `to`,
/// larger than it is too, as Discord's popup shows it.
fn contain(from: (u32, u32), to: (u32, u32)) -> (u32, u32) {
    let scale = f64::min(
        f64::from(to.0) / f64::from(from.0.max(1)),
        f64::from(to.1) / f64::from(from.1.max(1)),
    );
    let side =
        |side: u32, most: u32| ((f64::from(side) * scale).round() as u32).clamp(1, most.max(1));
    (side(from.0, to.0), side(from.1, to.1))
}

/// A listed screen or window: whether it's a window, and its id.
type Key = (bool, u64);

fn key(source: &Source) -> Option<Key> {
    match source {
        Source::Display(id) => Some((false, *id)),
        Source::Window(id) => Some((true, *id)),
        _ => None,
    }
}

/// The pictures of what's listed.
struct Pictures {
    looks: Looks,
    #[cfg(all(windows, hwenc))]
    card: Option<crate::card::Card>,
    #[cfg(all(windows, hwenc))]
    fast: HashMap<Key, Fast>,
    /// What the card doesn't take, and when libwebrtc took it last.
    slow: HashMap<Key, Option<Instant>>,
}

/// A screen or window the card takes pictures of.
#[cfg(all(windows, hwenc))]
struct Fast {
    capture: crate::card::Capture,
    painter: Option<crate::card::Painter>,
    /// The last picture sent, which one the same as isn't sent again.
    last: Vec<u8>,
}

impl Pictures {
    fn new(looks: Looks) -> Self {
        Self {
            looks,
            #[cfg(all(windows, hwenc))]
            card: crate::card::Card::any()
                .inspect_err(|error| {
                    tracing::info!("pictures without the graphics card: {error:#}")
                })
                .ok(),
            #[cfg(all(windows, hwenc))]
            fast: HashMap::new(),
            slow: HashMap::new(),
        }
    }

    /// Starts taking pictures of what's new among `listed`, and stops with
    /// what's gone.
    fn keep(&mut self, listed: &[Shareable]) {
        let there: HashMap<Key, &Source> = listed
            .iter()
            .filter_map(|listed| Some((key(&listed.source)?, &listed.source)))
            .collect();
        self.slow.retain(|key, _| there.contains_key(key));
        #[cfg(all(windows, hwenc))]
        self.fast
            .retain(|key, seen| there.contains_key(key) && !seen.capture.closed());
        for (key, source) in there {
            if self.slow.contains_key(&key) {
                continue;
            }
            #[cfg(all(windows, hwenc))]
            {
                if self.fast.contains_key(&key) {
                    continue;
                }
                if let Some(card) = &self.card {
                    match crate::card::Capture::start(card, source, false, self.looks.every, 1) {
                        Ok(capture) => {
                            self.fast.insert(
                                key,
                                Fast {
                                    capture,
                                    painter: None,
                                    last: Vec::new(),
                                },
                            );
                            continue;
                        }
                        Err(error) => tracing::debug!(?source, "not on the card: {error:#}"),
                    }
                }
            }
            let _ = source;
            self.slow.insert(key, None);
        }
    }

    /// Adds each new picture the card has to `into`. Whether some have none
    /// yet.
    fn take(&mut self, into: &mut Vec<Report>) -> bool {
        #[cfg(all(windows, hwenc))]
        if let Some(card) = &self.card {
            let mut awaited = false;
            let mut failed = Vec::new();
            for (&(window, id), seen) in &mut self.fast {
                match seen.next(card, self.looks.picture) {
                    Ok(Some((from, (width, height)))) => into.push(Report::Screen {
                        id,
                        source_width: from.0,
                        source_height: from.1,
                        window,
                        width,
                        height,
                        bgra: seen.last.clone(),
                    }),
                    Ok(None) => awaited |= seen.last.is_empty(),
                    Err(error) => {
                        tracing::debug!(id, window, "no picture from the card: {error:#}");
                        failed.push((window, id));
                    }
                }
            }
            for key in failed {
                self.fast.remove(&key);
                self.slow.insert(key, None);
            }
            return awaited;
        }
        let _ = into;
        false
    }

    /// One picture of those the card doesn't take, the longest waiting.
    fn slow(&mut self, stop: &AtomicBool, report: &mut dyn FnMut(Report)) {
        let due = self
            .slow
            .iter_mut()
            .filter(|(_, at)| at.is_none_or(|at| at.elapsed() >= SLOW_EVERY))
            .min_by_key(|(_, at)| **at);
        let Some((&(window, id), at)) = due else {
            return;
        };
        *at = Some(Instant::now());
        match stream_worker::glance_at(id, window, stop) {
            Ok(Some(picture)) => {
                let from = (picture.width(), picture.height());
                let (width, height) = contain(from, self.looks.picture);
                let mut bgra = vec![0; (width * height * 4) as usize];
                stream_worker::i420(&picture).to_rgba(&mut Vec::new(), &mut bgra, width, height);
                for pixel in bgra.as_chunks_mut::<4>().0 {
                    pixel.swap(0, 2);
                }
                report(Report::Screen {
                    id,
                    source_width: from.0,
                    source_height: from.1,
                    window,
                    width,
                    height,
                    bgra,
                });
            }
            Ok(None) => tracing::info!(id, window, "no picture of it came"),
            Err(error) => tracing::info!(id, window, "no picture of it: {error:#}"),
        }
    }
}

#[cfg(all(windows, hwenc))]
impl Fast {
    /// The size of what's pictured and of its new picture, which is in
    /// `last`, shown whole in `bounds`; none when nothing changed.
    fn next(
        &mut self,
        card: &crate::card::Card,
        bounds: (u32, u32),
    ) -> anyhow::Result<Option<((u32, u32), (u32, u32))>> {
        let Some(picture) = self.capture.next(card)? else {
            return Ok(None);
        };
        let from = picture.size;
        let to = contain(from, bounds);
        // The card blends too few pixels when it makes a picture much
        // smaller: it stops at twice the size, and each four become one here.
        let halves = from.0 > to.0 * 2 && from.1 > to.1 * 2;
        let drawn = if halves { (to.0 * 2, to.1 * 2) } else { to };
        if !self
            .painter
            .as_ref()
            .is_some_and(|painter| painter.fits(from, drawn))
        {
            self.painter = Some(crate::card::Painter::for_eyes(card, from, drawn)?);
        }
        let painter = self.painter.as_mut().expect("made above");
        painter.paint(card, &picture)?;
        drop(picture);
        let row = to.0 as usize * 4;
        let mut pixels = vec![0u8; row * to.1 as usize];
        let mut above: Vec<u8> = Vec::new();
        card.read(painter, |at, line| {
            if !halves {
                pixels[at * row..(at + 1) * row].copy_from_slice(line);
            } else if at % 2 == 0 {
                above.clear();
                above.extend_from_slice(line);
            } else {
                let into = &mut pixels[at / 2 * row..(at / 2 + 1) * row];
                for ((into, a), b) in into
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(above.as_chunks::<8>().0)
                    .zip(line.as_chunks::<8>().0)
                {
                    for part in 0..4 {
                        let sum = u16::from(a[part])
                            + u16::from(a[part + 4])
                            + u16::from(b[part])
                            + u16::from(b[part + 4]);
                        into[part] = ((sum + 2) / 4) as u8;
                    }
                }
            }
        })?;
        if pixels == self.last {
            return Ok(None);
        }
        self.last = pixels;
        Ok(Some((from, to)))
    }
}

/// The windows whose icons were sent.
#[derive(Default)]
struct Icons(Vec<u64>);

impl Icons {
    /// Sends the icons of the windows new among `listed`.
    fn keep(&mut self, listed: &[Shareable], side: u32, report: &mut dyn FnMut(Report)) {
        let windows: Vec<u64> = listed
            .iter()
            .filter_map(|listed| match listed.source {
                Source::Window(id) => Some(id),
                _ => None,
            })
            .collect();
        for &id in windows.iter().filter(|id| !self.0.contains(id)) {
            if let Some(bgra) = icon(id, side.max(1)) {
                report(Report::Icon { id, side, bgra });
            }
        }
        self.0 = windows;
    }
}

/// `pixels` of a picture `from` wide and tall, `side` square: each pixel the
/// mean of those it stands for, whole and in part.
#[cfg_attr(not(windows), allow(dead_code))]
fn shrink(pixels: &[u8], from: (usize, usize), side: usize) -> Vec<u8> {
    let spans = |from: usize| -> Vec<Vec<(usize, f32)>> {
        let step = from as f32 / side as f32;
        (0..side)
            .map(|at| {
                let (start, end) = (at as f32 * step, (at + 1) as f32 * step);
                (start as usize..(end.ceil() as usize).min(from))
                    .map(|pixel| {
                        let part = (end.min(pixel as f32 + 1.0) - start.max(pixel as f32)).max(0.0);
                        (pixel, part / step)
                    })
                    .collect()
            })
            .collect()
    };
    let (across, down) = (spans(from.0), spans(from.1));
    let mut small = Vec::with_capacity(side * side * 4);
    for rows in &down {
        for columns in &across {
            let mut sum = [0.0f32; 4];
            for &(y, tall) in rows {
                for &(x, wide) in columns {
                    let at = (y * from.0 + x) * 4;
                    for (sum, &value) in sum.iter_mut().zip(&pixels[at..at + 4]) {
                        *sum += f32::from(value) * tall * wide;
                    }
                }
            }
            small.extend(sum.map(|value| value.round().clamp(0.0, 255.0) as u8));
        }
    }
    small
}

/// A window's icon, `side` across: blue, green, red and alpha, multiplied
/// by it. None for a window without one.
#[cfg(not(windows))]
fn icon(_window: u64, _side: u32) -> Option<Vec<u8>> {
    None
}

#[cfg(windows)]
fn icon(window: u64, side: u32) -> Option<Vec<u8>> {
    use windows::Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{
            GCLP_HICON, GCLP_HICONSM, GetClassLongPtrW, HICON, ICON_BIG, ICON_SMALL, ICON_SMALL2,
            SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_GETICON,
        },
    };
    let window = HWND(window as usize as *mut _);
    let asked = |which: u32| {
        let mut icon = 0usize;
        // SAFETY: the system checks the handle, and the place written to
        // outlives the call, which a window that hangs can't hold up.
        unsafe {
            SendMessageTimeoutW(
                window,
                WM_GETICON,
                WPARAM(which as usize),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                20,
                Some(&mut icon),
            )
        };
        icon
    };
    // SAFETY: the system checks the handle.
    let class = |which| unsafe { GetClassLongPtrW(window, which) };
    // In the order Discord's client asks.
    let found = [
        &(|| asked(ICON_BIG)) as &dyn Fn() -> usize,
        &|| class(GCLP_HICON),
        &|| asked(ICON_SMALL),
        &|| asked(ICON_SMALL2),
        &|| class(GCLP_HICONSM),
    ]
    .into_iter()
    .map(|ask| ask())
    .find(|&icon| icon != 0)?;
    let (pixels, size) = drawn(HICON(found as *mut _))?;
    Some(shrink(&pixels, size, side as usize))
}

/// An icon's pixels, blue, green, red and alpha, multiplied by it, and its
/// size.
#[cfg(windows)]
fn drawn(
    icon: windows::Win32::UI::WindowsAndMessaging::HICON,
) -> Option<(Vec<u8>, (usize, usize))> {
    use windows::Win32::{
        Graphics::Gdi::{
            BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC,
            GetDIBits, GetObjectW, HBITMAP, ReleaseDC,
        },
        UI::WindowsAndMessaging::{GetIconInfo, ICONINFO},
    };
    /// The largest icon looked at; Windows' own go up to 256.
    const LARGEST: i32 = 1024;
    let mut parts = ICONINFO::default();
    // SAFETY: the place written to outlives the call.
    unsafe { GetIconInfo(icon, &mut parts) }.ok()?;
    let read = |bitmap: HBITMAP, (width, height): (i32, i32)| -> Option<Vec<u8>> {
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        let mut wanted = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // From the top.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: the buffer holds the rows asked for, in the format asked.
        let rows = unsafe {
            let screen = GetDC(None);
            let rows = GetDIBits(
                screen,
                bitmap,
                0,
                height as u32,
                Some(pixels.as_mut_ptr().cast()),
                &mut wanted,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, screen);
            rows
        };
        (rows == height).then_some(pixels)
    };
    let picture = || {
        let mut told = BITMAP::default();
        // SAFETY: the structure is as large as said, and outlives the call.
        let known = unsafe {
            GetObjectW(
                parts.hbmColor.into(),
                size_of::<BITMAP>() as i32,
                Some(std::ptr::from_mut(&mut told).cast()),
            )
        };
        let size = (told.bmWidth, told.bmHeight);
        if known == 0 || !(1..=LARGEST).contains(&size.0) || !(1..=LARGEST).contains(&size.1) {
            return None;
        }
        let mut pixels = read(parts.hbmColor, size)?;
        // An old icon has no alpha: its mask says what shows, in black.
        if pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0) {
            let mask = read(parts.hbmMask, size)?;
            for (pixel, mask) in pixels
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(mask.as_chunks::<4>().0)
            {
                pixel[3] = if mask[0] == 0 { 255 } else { 0 };
            }
        }
        for [b, g, r, a] in pixels.as_chunks_mut::<4>().0 {
            let alpha = u16::from(*a);
            for part in [b, g, r] {
                *part = ((u16::from(*part) * alpha + 127) / 255) as u8;
            }
        }
        Some((pixels, (size.0 as usize, size.1 as usize)))
    };
    let picture = picture();
    // SAFETY: GetIconInfo made both for its caller to delete; a null one is
    // refused.
    unsafe {
        let _ = DeleteObject(parts.hbmColor.into());
        let _ = DeleteObject(parts.hbmMask.into());
    }
    picture
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_shows_whole_in_its_box_large_or_small() {
        assert_eq!(contain((1920, 1080), (439, 247)), (439, 247));
        assert_eq!(contain((1080, 1920), (439, 247)), (139, 247));
        assert_eq!(contain((3440, 1440), (439, 247)), (439, 184));
        // A small window's grows, as Discord's popup shows it.
        assert_eq!(contain((200, 90), (439, 247)), (439, 198));
        assert_eq!(contain((0, 0), (439, 247)).0, 1);
        assert_eq!(contain((5000, 1), (439, 247)), (439, 1));
    }

    #[test]
    fn an_icon_shrinks_to_the_mean_of_what_each_pixel_stands_for() {
        // Four pixels to one.
        let pixels: Vec<u8> = [0, 40, 80, 120]
            .iter()
            .flat_map(|&value| [value, value, value, 255])
            .collect();
        assert_eq!(shrink(&pixels, (2, 2), 1), [60, 60, 60, 255]);
        // Three across to two: each takes half of the middle one.
        let pixels: Vec<u8> = (0..3)
            .flat_map(|_| [[0, 0, 0, 255], [90, 90, 90, 255], [240, 240, 240, 255]])
            .flatten()
            .collect();
        let small = shrink(&pixels, (3, 3), 2);
        assert_eq!(small[..8], [30, 30, 30, 255, 190, 190, 190, 255]);
        assert_eq!(small[8..], small[..8]);
        // Its own size stays as it is.
        assert_eq!(shrink(&pixels, (3, 3), 3), pixels);
    }

    /// Shows a window of this test's own, under every other, lists what there
    /// is to share, and finds the window by its name, icon and picture, then
    /// again once it changed colour. `YAPFAST_GLANCE` names a folder to leave
    /// the picture and icon in.
    #[cfg(all(windows, hwenc))]
    #[test]
    #[ignore = "needs a desktop, on which it shows a window under the others"]
    fn finds_a_window_with_its_icon_and_pictures() {
        let mut shown = crate::card::test_window::Elsewhere::show();
        let id = shown.id;
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let (reports, received) = std::sync::mpsc::channel();
        let (looks, stopper) = (
            Looks {
                picture: (439, 247),
                icon: 16,
                every: Duration::from_millis(300),
            },
            stop.clone(),
        );
        let started = Instant::now();
        let watching = std::thread::spawn(move || {
            crate::stream_worker::see_real_pixels();
            watch(looks, &stopper, &mut |report| {
                reports.send((started.elapsed(), report)).unwrap();
            });
        });
        let folder = std::env::var_os("YAPFAST_GLANCE").map(std::path::PathBuf::from);
        let save = |name: &str, bgra: &[u8], width: u32, height: u32| {
            let Some(folder) = &folder else { return };
            let mut rgba = bgra.to_vec();
            for pixel in rgba.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            image::RgbaImage::from_raw(width, height, rgba)
                .unwrap()
                .save(folder.join(name))
                .unwrap();
        };
        let (mut named, mut with_icon, mut pictures, mut others) = (None, None, vec![], 0);
        let mut first_list = None;
        while started.elapsed() < Duration::from_secs(4) && pictures.len() < 2 {
            let Ok((at, report)) = received.recv_timeout(Duration::from_millis(20)) else {
                continue;
            };
            match report {
                Report::Shareable(listed) => {
                    first_list.get_or_insert((at, listed.len()));
                    named = named.or_else(|| {
                        let found = listed.iter().find(|one| one.source == Source::Window(id));
                        found.map(|one| (at, one.title.clone()))
                    });
                }
                Report::Icon { id: of, side, bgra } if of == id => {
                    save("icon.png", &bgra, side, side);
                    with_icon = Some((at, side, bgra));
                }
                Report::Screen {
                    id: of,
                    window: true,
                    width,
                    height,
                    bgra,
                    ..
                } if of == id => {
                    save(
                        &format!("window-{}.png", pictures.len()),
                        &bgra,
                        width,
                        height,
                    );
                    pictures.push((at, width, height, bgra));
                    shown.turn_blue();
                }
                Report::Screen { .. } => others += 1,
                _ => {}
            }
        }
        stop.store(true, Ordering::Relaxed);
        watching.join().unwrap();
        eprintln!(
            "first list after {first_list:?}, named {named:?}, icon after {:?}, pictures after {:?}, {others} others",
            with_icon.as_ref().map(|icon| icon.0),
            pictures.iter().map(|picture| picture.0).collect::<Vec<_>>(),
        );
        assert_eq!(named.expect("it's listed").1, "Gabbro test window");
        let (_, side, icon) = with_icon.expect("its icon came");
        assert_eq!((side, icon.len()), (16, 16 * 16 * 4));
        assert!(icon.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 255));
        assert_eq!(pictures.len(), 2, "one before and one after it changed");
        let at = |picture: &(Duration, u32, u32, Vec<u8>), x: u32, y: u32| -> [u8; 4] {
            let at = ((y * picture.1 + x) * 4) as usize;
            picture.3[at..at + 4].try_into().unwrap()
        };
        for picture in &pictures {
            assert_eq!((picture.1, picture.2), (439, 247));
            let near = |seen: [u8; 4], wanted: [u8; 4]| {
                seen.iter()
                    .zip(wanted)
                    .all(|(&seen, wanted)| seen.abs_diff(wanted) <= 3)
            };
            let first = if picture.0 == pictures[0].0 {
                [0, 0, 255, 255]
            } else {
                [255, 0, 0, 255]
            };
            assert!(
                near(at(picture, 60, 120), first),
                "{:?}",
                at(picture, 60, 120)
            );
            assert!(near(at(picture, 220, 120), [0, 255, 0, 255]));
            // Stripes a pixel wide are an even grey, not bands.
            let greys: Vec<u8> = (310..430).map(|x| at(picture, x, 120)[1]).collect();
            let (least, most) = (greys.iter().min().unwrap(), greys.iter().max().unwrap());
            eprintln!("stripes: {least} to {most}");
        }
    }
}
