//! Watching a stream on the graphics chip, on Windows.
//!
//! Every graphics chip since about 2012 decodes H264 by itself, beside what
//! it draws games with. Windows' own decoder drives it, and the card's video
//! processor then scales the picture to the size it's shown at and turns it
//! into the window's colours, so only that much comes down to memory. Ten
//! seconds of a 1080p stream at 60 fps take about 1 s of a processor's time
//! this way, against 3.3 s with FFmpeg, and 5.8 s as H265.

use std::{mem::ManuallyDrop, sync::OnceLock};

use anyhow::{Context as _, Result, bail, ensure};
use windows::{
    Win32::{
        Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D},
        Media::MediaFoundation::{
            IMFActivate, IMFDXGIBuffer, IMFDXGIDeviceManager, IMFMediaType, IMFSample,
            IMFTransform, MF_E_NOTACCEPTING, MF_E_TRANSFORM_NEED_MORE_INPUT,
            MF_E_TRANSFORM_STREAM_CHANGE, MF_LOW_LATENCY, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
            MF_MT_MAJOR_TYPE, MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_SUBTYPE, MF_SA_D3D11_AWARE,
            MF_VERSION, MFCreateDXGIDeviceManager, MFCreateMediaType, MFCreateMemoryBuffer,
            MFCreateSample, MFMediaType_Video, MFSTARTUP_LITE, MFStartup, MFT_CATEGORY_VIDEO_DECODER,
            MFT_ENUM_FLAG_SYNCMFT, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
            MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_MESSAGE_SET_D3D_MANAGER,
            MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO,
            MFTEnumEx, MFVideoArea, MFVideoFormat_H264, MFVideoFormat_NV12,
            MFVideoInterlace_MixedInterlaceOrProgressive,
        },
        System::Com::CoTaskMemFree,
    },
    core::Interface,
};

use crate::card::{Card, Painter};

/// Windows' H264 decoder on the graphics chip.
pub struct Chip {
    transform: IMFTransform,
    card: Card,
    /// What the decoder finds the card by, kept for as long as it runs.
    _manager: IMFDXGIDeviceManager,
    painter: Option<Painter>,
    /// The size of the pictures, without the rows their blocks fill up.
    size: (u32, u32),
    /// The newest picture and its place in its texture.
    picture: Option<(ID3D11Texture2D, u32, IMFSample)>,
    frames: i64,
}

// SAFETY: one thread uses the decoder at a time, its card is told to lock
// itself, and the transform is Windows' own, which is free threaded.
unsafe impl Send for Chip {}

impl Chip {
    pub fn new() -> Result<Self> {
        let card = Card::any()?;
        static STARTED: OnceLock<bool> = OnceLock::new();
        // SAFETY: a plain call, never undone: the process ends with it.
        ensure!(
            *STARTED.get_or_init(|| unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) }.is_ok()),
            "Windows' media parts didn't start"
        );
        let transform = decoder()?;
        // SAFETY: every object and every place written to outlives its call.
        unsafe {
            let settings = transform.GetAttributes()?;
            ensure!(
                settings.GetUINT32(&MF_SA_D3D11_AWARE).unwrap_or(0) != 0,
                "Windows' decoder doesn't use the chip"
            );
            // Each picture as it's decoded, not some frames later.
            settings.SetUINT32(&MF_LOW_LATENCY, 1)?;
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.context("no manager for the card")?;
            manager.ResetDevice(card.d3d(), token)?;
            transform
                .ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)
                .context("the decoder doesn't take this card")?;
            let input: IMFMediaType = MFCreateMediaType()?;
            input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            input.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            input.SetUINT32(
                &MF_MT_INTERLACE_MODE,
                MFVideoInterlace_MixedInterlaceOrProgressive.0 as u32,
            )?;
            transform.SetInputType(0, &input, 0)?;
            let mut chip = Self {
                transform,
                card,
                _manager: manager,
                painter: None,
                size: (0, 0),
                picture: None,
                frames: 0,
            };
            chip.choose_output()?;
            let given = chip.transform.GetOutputStreamInfo(0)?.dwFlags;
            ensure!(
                given & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0,
                "the chip doesn't decode H264"
            );
            chip.transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            chip.transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(chip)
        }
    }

    /// The size of the pictures it decodes now.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Takes the decoder's NV12 and notes the pictures' size, as at the start
    /// and whenever the stream's changes.
    fn choose_output(&mut self) -> Result<()> {
        for index in 0.. {
            // SAFETY: plain calls on live objects; the blob's bytes are the
            // area's own.
            unsafe {
                let Ok(kind) = self.transform.GetOutputAvailableType(0, index) else {
                    break;
                };
                if kind.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_NV12 {
                    continue;
                }
                self.transform.SetOutputType(0, &kind, 0)?;
                let size = kind.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
                self.size = ((size >> 32) as u32, size as u32);
                let mut area = MFVideoArea::default();
                let bytes = std::slice::from_raw_parts_mut(
                    (&raw mut area).cast::<u8>(),
                    size_of::<MFVideoArea>(),
                );
                if kind
                    .GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, bytes, None)
                    .is_ok()
                    && area.Area.cx > 0
                    && area.Area.cy > 0
                {
                    self.size = (area.Area.cx as u32, area.Area.cy as u32);
                }
                return Ok(());
            }
        }
        bail!("the decoder gives no pictures Gabbro reads")
    }

    /// Decodes a whole frame. False while the decoder holds its picture back.
    pub fn decode(&mut self, frame: &[u8]) -> Result<bool> {
        // SAFETY: the buffer is locked for as long as it's written, and holds
        // the frame's length.
        let sample = unsafe {
            let buffer = MFCreateMemoryBuffer(frame.len() as u32)?;
            let mut start = std::ptr::null_mut();
            buffer.Lock(&mut start, None, None)?;
            std::ptr::copy_nonoverlapping(frame.as_ptr(), start, frame.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(frame.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            // In tenths of a microsecond; only their order counts.
            sample.SetSampleTime(self.frames * 166_667)?;
            sample.SetSampleDuration(166_667)?;
            sample
        };
        self.frames += 1;
        // The last picture goes back to the decoder, which has only so many.
        self.picture = None;
        // SAFETY: plain calls on live objects.
        match unsafe { self.transform.ProcessInput(0, &sample, 0) } {
            Err(error) if error.code() == MF_E_NOTACCEPTING => {
                self.take()?;
                // SAFETY: as above.
                unsafe { self.transform.ProcessInput(0, &sample, 0) }?;
            }
            taken => taken?,
        }
        self.take()
    }

    /// Takes every picture that's ready, and keeps the newest.
    fn take(&mut self) -> Result<bool> {
        let mut found = false;
        // A stream changes its size once at most between two pictures.
        for _ in 0..32 {
            let mut output = [MFT_OUTPUT_DATA_BUFFER::default()];
            let mut status = 0;
            // SAFETY: the decoder brings its own sample, which is taken out of
            // the buffer, with any events, to be let go of.
            let (result, sample) = unsafe {
                let result = self.transform.ProcessOutput(0, &mut output, &mut status);
                let [output] = &mut output;
                let sample = ManuallyDrop::take(&mut output.pSample);
                drop(ManuallyDrop::take(&mut output.pEvents));
                (result, sample)
            };
            match result {
                Ok(()) => {}
                Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => break,
                Err(error) if error.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    self.choose_output()?;
                    continue;
                }
                Err(error) => return Err(error).context("the chip didn't decode a frame"),
            }
            let Some(sample) = sample else { continue };
            // SAFETY: plain calls on live objects; the texture is written
            // where the call is told to.
            unsafe {
                let buffer: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast()?;
                let mut texture: Option<ID3D11Texture2D> = None;
                buffer.GetResource(
                    &ID3D11Texture2D::IID,
                    (&raw mut texture).cast::<*mut std::ffi::c_void>(),
                )?;
                let texture = texture.context("a picture without a texture")?;
                self.picture = Some((texture, buffer.GetSubresourceIndex()?, sample));
            }
            found = true;
        }
        Ok(found)
    }

    /// Writes the newest picture, `to` large, as RGBA into `pixels`.
    pub fn show(&mut self, to: (u32, u32), pixels: &mut [u8]) -> Result<()> {
        let Some((texture, index, _)) = &self.picture else {
            bail!("no picture to show");
        };
        let painter = match &mut self.painter {
            Some(painter) if painter.fits(self.size, to) => painter,
            painter => painter.insert(Painter::for_video(&self.card, self.size, to)?),
        };
        painter.paint_texture(&self.card, texture, *index)?;
        let stride = to.0 as usize * 4;
        self.card.read(painter, |row, bytes| {
            let (into, _) = pixels[row * stride..][..stride].as_chunks_mut::<4>();
            let (from, _) = bytes.as_chunks::<4>();
            for (into, from) in into.iter_mut().zip(from) {
                *into = [from[2], from[1], from[0], 0xff];
            }
        })
    }

}

/// Windows' own H264 decoder.
fn decoder() -> Result<IMFTransform> {
    let wanted = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_H264,
    };
    let (mut list, mut count) = (std::ptr::null_mut::<Option<IMFActivate>>(), 0);
    // SAFETY: the list is Windows' own, of `count` entries, each taken out
    // once before the list is freed.
    unsafe {
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_DECODER,
            MFT_ENUM_FLAG_SYNCMFT,
            Some(&wanted),
            None,
            &mut list,
            &mut count,
        )?;
        let found: Vec<IMFActivate> = (0..count as usize)
            .filter_map(|index| list.add(index).read())
            .collect();
        CoTaskMemFree(Some(list.cast()));
        let first = found.first().context("Windows has no H264 decoder")?;
        Ok(first.ActivateObject()?)
    }
}

impl Card {
    fn d3d(&self) -> &ID3D11Device {
        self.direct()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frames of an Annex B recording with access unit delimiters.
    fn units(file: &[u8]) -> Vec<&[u8]> {
        let mut starts: Vec<usize> = (0..file.len() - 4)
            .filter(|&at| file[at..at + 4] == [0, 0, 0, 1] && file[at + 4] & 0x1f == 9)
            .collect();
        starts.push(file.len());
        starts.windows(2).map(|ends| &file[ends[0]..ends[1]]).collect()
    }

    /// The chip gives a picture for each frame, in the colours FFmpeg's has.
    /// A machine without such a chip has nothing to check.
    #[test]
    fn the_chip_shows_what_ffmpeg_does() {
        let Ok(mut chip) = Chip::new() else { return };
        let file = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../testing/fixtures/stream-h264.h264"),
        )
        .unwrap();
        let mut soft = crate::decode::Decoder::new(yapfast_discord::rtp::Codec::H264).unwrap();
        let mut compared = 0;
        for unit in units(&file).into_iter().take(20) {
            let shown = chip.decode(unit).unwrap();
            let Some(picture) = soft.decode(unit).unwrap() else {
                continue;
            };
            assert!(shown, "a picture for each frame");
            let size = (picture.width, picture.height);
            assert_eq!(chip.size(), size);
            let length = size.0 as usize * size.1 as usize * 4;
            let (mut ours, mut theirs) = (vec![0; length], vec![0; length]);
            chip.show(size, &mut ours).unwrap();
            picture.to_rgba(&mut theirs);
            let apart: u64 = ours
                .iter()
                .zip(&theirs)
                .map(|(a, b)| u64::from(a.abs_diff(*b)))
                .sum();
            assert!(apart / (length as u64) < 4, "{} apart", apart / length as u64);
            compared += 1;
        }
        assert!(compared > 5);
        // Smaller, as a tile shows it.
        let mut small = vec![0; 160 * 90 * 4];
        chip.show((160, 90), &mut small).unwrap();
        assert!(small.as_chunks::<4>().0.iter().any(|pixel| pixel[0] > 60));
    }

    /// What a recording costs, for comparing: `YAPFAST_WATCH_FILE` names it.
    #[test]
    #[ignore = "measures a recording named by YAPFAST_WATCH_FILE"]
    fn measures_a_recording() {
        let file = std::fs::read(std::env::var("YAPFAST_WATCH_FILE").unwrap()).unwrap();
        let (mut pixels, to) = (vec![0; 1280 * 720 * 4], (1280, 720));
        let spent = || {
            use windows::Win32::{
                Foundation::FILETIME,
                System::Threading::{GetCurrentProcess, GetProcessTimes},
            };
            let mut times = [FILETIME::default(); 4];
            let [a, b, c, d] = &mut times;
            // SAFETY: each place written to outlives the call.
            unsafe { GetProcessTimes(GetCurrentProcess(), a, b, c, d) }.unwrap();
            let whole = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
            (whole(times[2]) + whole(times[3])) as f64 / 1e7
        };
        let frames = units(&file);
        // At the pace a stream comes, as waiting costs its own share.
        let pace = |from: std::time::Instant, frame: usize| {
            let due = from + std::time::Duration::from_secs_f64(frame as f64 / 60.0);
            std::thread::sleep(due.saturating_duration_since(std::time::Instant::now()));
        };
        let mut chip = Chip::new().unwrap();
        let (before, clock) = (spent(), std::time::Instant::now());
        for (at, unit) in frames.iter().enumerate() {
            pace(clock, at);
            chip.decode(unit).unwrap();
        }
        println!("chip, not shown: {:.2} s of processor", spent() - before);
        let mut chip = Chip::new().unwrap();
        let (before, clock) = (spent(), std::time::Instant::now());
        for (at, unit) in frames.iter().enumerate() {
            pace(clock, at);
            if chip.decode(unit).unwrap() {
                chip.show(to, &mut pixels).unwrap();
            }
        }
        println!("chip: {} frames, {:.2} s of processor, {:.2} s", frames.len(), spent() - before, clock.elapsed().as_secs_f64());
        let mut soft = crate::decode::Decoder::new(yapfast_discord::rtp::Codec::H264).unwrap();
        let mut scratch = Vec::new();
        let (before, clock) = (spent(), std::time::Instant::now());
        for (at, unit) in frames.iter().enumerate() {
            pace(clock, at);
            if let Some(picture) = soft.decode(unit).unwrap() {
                picture.i420().to_rgba(&mut scratch, &mut pixels, to.0, to.1);
            }
        }
        println!("ffmpeg: {} frames, {:.2} s of processor, {:.2} s", frames.len(), spent() - before, clock.elapsed().as_secs_f64());
    }
}
