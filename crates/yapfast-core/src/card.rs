//! Pictures of screens and windows that stay on the graphics card, on Windows.
//!
//! Windows.Graphics.Capture gives each picture as a Direct3D 11 texture. The
//! card's own video processor scales it and turns it into the colours an
//! encoder reads, in one step, into a texture NVIDIA's encoder reads where it
//! is ([`crate::encode`]). Through memory instead, a 1080p screen at 60 fps is
//! 500 MB a second down from the card, converted and scaled by the processor,
//! and 180 MB a second up again, beside a game that wants all three. Only small
//! pictures come down here: previews ([`Card::read`]).

use std::{
    mem::ManuallyDrop,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context as _, Result, bail, ensure};
use windows::{
    Foundation::{TimeSpan, TypedEventHandler},
    Graphics::{
        Capture::{
            Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
            GraphicsCaptureSession,
        },
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::{HMODULE, HWND, LPARAM, RECT, TRUE},
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN},
            Direct3D11::{
                D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
                D3D11_SDK_VERSION, D3D11_TEX2D_VPIV, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
                D3D11_USAGE_STAGING, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                D3D11_VIDEO_PROCESSOR_CONTENT_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC,
                D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC,
                D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_STREAM,
                D3D11_VIDEO_USAGE_OPTIMAL_SPEED, D3D11_VPIV_DIMENSION_TEXTURE2D,
                D3D11_VPOV_DIMENSION_TEXTURE2D, D3D11CreateDevice, ID3D11Device,
                ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D, ID3D11VideoContext1,
                ID3D11VideoDevice, ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
                ID3D11VideoProcessorOutputView,
            },
            Dxgi::{
                Common::{
                    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
                    DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601, DXGI_FORMAT,
                    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
                },
                CreateDXGIFactory1, DXGI_ERROR_WAS_STILL_DRAWING, IDXGIAdapter, IDXGIDevice, IDXGIFactory1,
            },
            Gdi::{
                DISPLAY_DEVICE_ACTIVE, DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors,
                GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
            },
        },
        System::{
            Com::CoIncrementMTAUsage,
            WinRT::{
                Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
                Graphics::Capture::IGraphicsCaptureItemInterop,
            },
        },
    },
    core::{BOOL, Interface, factory},
};

use crate::stream_worker::Source;

/// NVIDIA's number among makers of cards.
const NVIDIA: u32 = 0x10de;
/// How many pictures of a shared screen or window the system may keep: made
/// but not taken yet, and the one being shown.
pub const SHARED: i32 = 3;

/// How long a picture may take to come down from a busy card.
const READ_MOST: Duration = Duration::from_secs(1);

/// A graphics card's Direct3D 11 device, with its video processor.
pub struct Card {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    video: ID3D11VideoDevice,
    processing: ID3D11VideoContext1,
    /// The same device, as Windows.Graphics.Capture knows it.
    shared: IDirect3DDevice,
}

// SAFETY: the device is told to lock itself, and its objects are free
// threaded; one thread uses a card at a time besides.
unsafe impl Send for Card {}

impl Card {
    /// The NVIDIA card, whose encoder reads textures.
    pub fn nvidia() -> Result<Self> {
        // SAFETY: plain calls that give an error rather than a null.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            for index in 0.. {
                let Ok(adapter) = factory.EnumAdapters1(index) else {
                    break;
                };
                if adapter.GetDesc1()?.VendorId == NVIDIA {
                    return Self::on(Some(&adapter.cast()?));
                }
            }
        }
        bail!("no NVIDIA card here")
    }

    /// The card the system would choose, for pictures that come down to
    /// memory.
    pub fn any() -> Result<Self> {
        Self::on(None)
    }

    fn on(adapter: Option<&IDXGIAdapter>) -> Result<Self> {
        let (mut device, mut context) = (None, None);
        // SAFETY: the places written to outlive the call, and the apartment's
        // count, never given back, keeps COM up for whichever thread uses the
        // card.
        unsafe {
            CoIncrementMTAUsage()?;
            D3D11CreateDevice(
                adapter,
                if adapter.is_some() {
                    D3D_DRIVER_TYPE_UNKNOWN
                } else {
                    D3D_DRIVER_TYPE_HARDWARE
                },
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .context("the card gave no device")?;
        }
        let device: ID3D11Device = device.context("the card gave no device")?;
        let context: ID3D11DeviceContext = context.context("the card gave no context")?;
        // The capture's own thread gives pictures on this device too.
        // SAFETY: a plain call on a live context.
        let _ = unsafe { context.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true) };
        let dxgi: IDXGIDevice = device.cast()?;
        // A game that keeps the card busy would hold these few small draws up
        // behind its own; the system may refuse, which only leaves them there.
        // SAFETY: as above.
        let _ = unsafe { dxgi.SetGPUThreadPriority(7) };
        // SAFETY: as above.
        let shared = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }?.cast()?;
        Ok(Self {
            video: device.cast().context("the card processes no video")?,
            processing: context.cast().context("the card processes no video")?,
            device,
            context,
            shared,
        })
    }

    /// The device, for a decoder on it.
    pub(crate) fn direct(&self) -> &ID3D11Device {
        &self.device
    }

    /// The device, for an encoder on it.
    pub fn device(&self) -> *mut std::ffi::c_void {
        self.device.as_raw()
    }

    fn texture(&self, (width, height): (u32, u32), format: DXGI_FORMAT) -> Result<ID3D11Texture2D> {
        let staging = format == DXGI_FORMAT_B8G8R8A8_UNORM && width == 0;
        debug_assert!(!staging);
        self.make(D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        })
    }

    fn make(&self, description: D3D11_TEXTURE2D_DESC) -> Result<ID3D11Texture2D> {
        let mut texture = None;
        // SAFETY: the description and the place written to outlive the call.
        unsafe {
            self.device
                .CreateTexture2D(&description, None, Some(&mut texture))
        }
        .context("the card has no room for a picture")?;
        texture.context("the card has no room for a picture")
    }

    /// Brings what `painter` last painted down to memory, giving `each` row of
    /// it, as blue, green, red and alpha, from the top.
    pub fn read(&self, painter: &mut Painter, mut each: impl FnMut(usize, &[u8])) -> Result<()> {
        ensure!(painter.format == DXGI_FORMAT_B8G8R8A8_UNORM, "not a picture to read");
        let (width, height) = painter.to;
        if painter.down.is_none() {
            painter.down = Some(self.make(D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: painter.format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            })?);
        }
        let down = painter.down.as_ref().expect("made above");
        // SAFETY: both textures have the same size and format, and the mapped
        // rows are read before they're given back.
        unsafe {
            self.context.CopyResource(down, &painter.target);
            // Asked at once, the driver keeps the processor busy until the
            // card is done, a millisecond or more each time: sleep instead.
            self.context.Flush();
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            let asked = std::time::Instant::now();
            loop {
                let given = self.context.Map(
                    down,
                    0,
                    D3D11_MAP_READ,
                    D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                    Some(&mut mapped),
                );
                match given {
                    Err(error)
                        if error.code() == DXGI_ERROR_WAS_STILL_DRAWING
                            && asked.elapsed() < READ_MOST =>
                    {
                        std::thread::sleep(Duration::from_micros(500));
                    }
                    given => break given.context("the card didn't give the picture back")?,
                }
            }
            for row in 0..height as usize {
                let start = mapped
                    .pData
                    .cast::<u8>()
                    .add(row * mapped.RowPitch as usize);
                each(row, std::slice::from_raw_parts(start, width as usize * 4));
            }
            self.context.Unmap(down, 0);
        }
        Ok(())
    }
}

/// Draws pictures of one size into a texture of another, in the colours it's
/// for.
pub struct Painter {
    from: (u32, u32),
    to: (u32, u32),
    format: DXGI_FORMAT,
    parts: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    target: ID3D11Texture2D,
    view: ID3D11VideoProcessorOutputView,
    /// Where [`Card::read`] brings it down through.
    down: Option<ID3D11Texture2D>,
}

// SAFETY: as for the card its objects belong to.
unsafe impl Send for Painter {}

impl Painter {
    /// One whose texture an encoder reads: NV12, in BT.601's limited range, as
    /// libyuv makes every other picture of Gabbro's.
    pub fn for_encoder(card: &Card, from: (u32, u32), to: (u32, u32)) -> Result<Self> {
        Self::new(card, from, to, DXGI_FORMAT_NV12)
    }

    /// One for a decoded video's pictures, NV12 in the colours libyuv reads
    /// every other as, which come down with [`Card::read`].
    pub fn for_video(card: &Card, from: (u32, u32), to: (u32, u32)) -> Result<Self> {
        let painter = Self::for_eyes(card, from, to)?;
        // SAFETY: the processor is the card's own.
        unsafe {
            card.processing.VideoProcessorSetStreamColorSpace1(
                &painter.processor,
                0,
                DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601,
            );
        }
        Ok(painter)
    }

    /// One whose picture is seen, and comes down with [`Card::read`].
    pub fn for_eyes(card: &Card, from: (u32, u32), to: (u32, u32)) -> Result<Self> {
        Self::new(card, from, to, DXGI_FORMAT_B8G8R8A8_UNORM)
    }

    fn new(card: &Card, from: (u32, u32), to: (u32, u32), format: DXGI_FORMAT) -> Result<Self> {
        ensure!(from.0 > 0 && from.1 > 0 && to.0 > 0 && to.1 > 0, "an empty picture");
        let rate = DXGI_RATIONAL {
            Numerator: 60,
            Denominator: 1,
        };
        let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: from.0,
            InputHeight: from.1,
            OutputFrameRate: rate,
            OutputWidth: to.0,
            OutputHeight: to.1,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
        };
        let target = card.texture(to, format)?;
        let whole = |(width, height): (u32, u32)| RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        };
        // SAFETY: the descriptions and the place written to outlive each call,
        // and every object is the card's own.
        unsafe {
            let parts = card
                .video
                .CreateVideoProcessorEnumerator(&content)
                .context("the card can't draw this size")?;
            let processor = card
                .video
                .CreateVideoProcessor(&parts, 0)
                .context("the card can't draw this size")?;
            let mut view = None;
            let description = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0::default(),
            };
            card.video
                .CreateVideoProcessorOutputView(&target, &parts, &description, Some(&mut view))
                .context("the card can't draw into this")?;
            let draws = &card.processing;
            draws.VideoProcessorSetStreamFrameFormat(
                &processor,
                0,
                D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            );
            // The driver's own sharpening and colour changes stay out of it.
            draws.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            draws.VideoProcessorSetStreamSourceRect(&processor, 0, true, Some(&whole(from)));
            draws.VideoProcessorSetStreamDestRect(&processor, 0, true, Some(&whole(to)));
            draws.VideoProcessorSetOutputTargetRect(&processor, true, Some(&whole(to)));
            draws.VideoProcessorSetStreamColorSpace1(
                &processor,
                0,
                DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
            );
            draws.VideoProcessorSetOutputColorSpace1(
                &processor,
                if format == DXGI_FORMAT_NV12 {
                    DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601
                } else {
                    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709
                },
            );
            Ok(Self {
                from,
                to,
                format,
                parts,
                processor,
                target,
                view: view.context("the card can't draw into this")?,
                down: None,
            })
        }
    }

    /// Whether it draws pictures of `from`'s size into one of `to`'s.
    pub fn fits(&self, from: (u32, u32), to: (u32, u32)) -> bool {
        (self.from, self.to) == (from, to)
    }

    /// The size it draws.
    pub fn size(&self) -> (u32, u32) {
        self.to
    }

    /// The texture it draws into, for an encoder to read.
    pub fn target(&self) -> *mut std::ffi::c_void {
        self.target.as_raw()
    }

    /// Draws `picture`, of the size this is for.
    pub fn paint(&self, card: &Card, picture: &Picture) -> Result<()> {
        self.paint_texture(card, &picture.texture, 0)
    }

    /// Draws the picture at `index` in `texture`.
    pub(crate) fn paint_texture(
        &self,
        card: &Card,
        texture: &ID3D11Texture2D,
        index: u32,
    ) -> Result<()> {
        let mut view = None;
        let description = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV {
                    MipSlice: 0,
                    ArraySlice: index,
                },
            },
        };
        // SAFETY: the descriptions and the view outlive the calls that read
        // them; the stream's borrowed view is dropped by hand after.
        unsafe {
            card.video
                .CreateVideoProcessorInputView(
                    texture,
                    &self.parts,
                    &description,
                    Some(&mut view),
                )
                .context("the card can't read this picture")?;
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: TRUE,
                pInputSurface: ManuallyDrop::new(view),
                ..Default::default()
            };
            let drawn = card.processing.VideoProcessorBlt(
                &self.processor,
                &self.view,
                0,
                std::slice::from_ref(&stream),
            );
            ManuallyDrop::drop(&mut stream.pInputSurface);
            drawn.context("the card didn't draw the picture")
        }
    }
}

/// A picture of a screen or window, on the card, until dropped.
pub struct Picture {
    texture: ID3D11Texture2D,
    /// How much of the texture, from its top left, the picture is.
    pub size: (u32, u32),
    frame: Direct3D11CaptureFrame,
}

// SAFETY: as for the card its texture belongs to.
unsafe impl Send for Picture {}

impl Drop for Picture {
    /// Gives the texture back for the next picture.
    fn drop(&mut self) {
        let _ = self.frame.Close();
    }
}

/// A screen or window being captured, from its opening until it's dropped.
pub struct Capture {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
    /// How many pictures the pool holds.
    pictures: i32,
    closed: Arc<AtomicBool>,
}

// SAFETY: the pool is free threaded.
unsafe impl Send for Capture {}

impl Capture {
    /// Captures a [`Source::Display`] or [`Source::Window`], with the pointer
    /// in it if `cursor`, giving a picture no more often than each `every`, and
    /// keeping up to `pictures` of them, each as large as the source.
    pub fn start(
        card: &Card,
        source: &Source,
        cursor: bool,
        every: Duration,
        pictures: i32,
    ) -> Result<Self> {
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        // SAFETY: the system checks the handles.
        let item: GraphicsCaptureItem = unsafe {
            match source {
                Source::Window(id) => interop.CreateForWindow(HWND(*id as *mut _)),
                Source::Display(id) => {
                    interop.CreateForMonitor(monitor(*id).context("that screen is gone")?)
                }
                _ => bail!("not a screen or window"),
            }
        }
        .context("that screen or window can't be captured")?;
        let size = item.Size()?;
        ensure!(size.Width > 0 && size.Height > 0, "an empty window");
        let closed = Arc::new(AtomicBool::new(false));
        let gone = closed.clone();
        item.Closed(&TypedEventHandler::new(move |_, _| {
            gone.store(true, Ordering::Relaxed);
            Ok(())
        }))?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &card.shared,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            pictures,
            size,
        )?;
        let session = pool.CreateCaptureSession(&item)?;
        let _ = session.SetIsCursorCaptureEnabled(cursor);
        // Windows 11 leaves out the yellow frame, and takes how often: at a
        // 240 Hz screen's pace, four pictures of five would be copied for
        // nothing. Earlier ones know neither, and capture all the same.
        let _ = session.SetIsBorderRequired(false);
        let _ = session.SetMinUpdateInterval(TimeSpan {
            Duration: (every.as_nanos() / 100) as i64,
        });
        session.StartCapture()?;
        Ok(Self {
            pool,
            session,
            size,
            pictures,
            closed,
        })
    }

    /// Whether the window closed or the screen went away.
    pub fn closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }

    /// The newest picture since the last one taken, or none when nothing has
    /// changed since.
    pub fn next(&mut self, card: &Card) -> Result<Option<Picture>> {
        let mut newest = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            if let Some(older) = newest.replace(frame) {
                let _ = older.Close();
            }
        }
        let Some(frame) = newest else {
            return Ok(None);
        };
        let content = frame.ContentSize()?;
        // SAFETY: the surface is a Direct3D 11 texture's, on this card.
        let texture: ID3D11Texture2D = unsafe {
            frame
                .Surface()?
                .cast::<IDirect3DDxgiInterfaceAccess>()?
                .GetInterface()?
        };
        // A window that grew shows cut off in textures of its old size: the
        // next ones are of its new one.
        let size = (
            content.Width.min(self.size.Width).max(1) as u32,
            content.Height.min(self.size.Height).max(1) as u32,
        );
        if (content.Width, content.Height) != (self.size.Width, self.size.Height)
            && content.Width > 0
            && content.Height > 0
        {
            self.pool.Recreate(
                &card.shared,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                self.pictures,
                content,
            )?;
            self.size = content;
        }
        Ok(Some(Picture {
            texture,
            size,
            frame,
        }))
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// The screens, by the numbers libwebrtc gives them.
pub fn screens() -> Vec<u64> {
    // As many display adapters' outputs as Windows numbers, with room.
    (0..64).filter(|&id| monitor(id).is_some()).collect()
}

/// A window's title, if it has one.
pub fn title(window: u64) -> Option<String> {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    let mut words = [0u16; 512];
    // SAFETY: the system checks the handle, and writes within the buffer.
    let length = unsafe { GetWindowTextW(HWND(window as usize as *mut _), &mut words) };
    let title = String::from_utf16_lossy(&words[..usize::try_from(length).unwrap_or(0)]);
    (!title.trim().is_empty()).then_some(title)
}

/// The monitor libwebrtc numbers `id`, as [`crate::stream_worker::shareable`]
/// lists it: by its place among the display adapters' active outputs.
fn monitor(id: u64) -> Option<HMONITOR> {
    let mut device = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure says its own size and outlives the call.
    let found = unsafe { EnumDisplayDevicesW(None, u32::try_from(id).ok()?, &mut device, 0) };
    if !found.as_bool() || !device.StateFlags.contains(DISPLAY_DEVICE_ACTIVE) {
        return None;
    }
    unsafe extern "system" fn each(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        found: LPARAM,
    ) -> BOOL {
        // SAFETY: the list given to EnumDisplayMonitors below, which waits.
        unsafe { (*(found.0 as *mut Vec<HMONITOR>)).push(monitor) };
        TRUE
    }
    let mut monitors: Vec<HMONITOR> = Vec::new();
    // SAFETY: the callback only adds to the list, which outlives the call.
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(each),
            LPARAM(std::ptr::from_mut(&mut monitors) as isize),
        )
    };
    monitors.into_iter().find(|&monitor| {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: the structure says it's the longer one, and outlives the call.
        let read = unsafe {
            GetMonitorInfoW(
                monitor,
                std::ptr::from_mut(&mut info).cast::<MONITORINFO>(),
            )
        };
        read.as_bool() && info.szDevice == device.DeviceName
    })
}

/// A window of a test's own, to capture: red, or blue once told, then green,
/// then stripes a pixel wide. It's under every other window, never active.
#[cfg(test)]
pub(crate) mod test_window {
    use windows::{
        Win32::{
            Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM},
            Graphics::Gdi::{
                BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect,
                PAINTSTRUCT,
            },
            System::LibraryLoader::GetModuleHandleW,
            UI::WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
                GetClientRect, GetWindowLongPtrW, HWND_BOTTOM, IDI_WARNING, LoadIconW, MSG,
                PM_REMOVE, PeekMessageW, RegisterClassW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
                SWP_SHOWWINDOW, SetWindowLongPtrW, SetWindowPos, WM_PAINT, WNDCLASSW,
                WS_EX_NOACTIVATE, WS_POPUP,
            },
        },
        core::{HSTRING, w},
    };

    pub(crate) struct Window(HWND);

    unsafe extern "system" fn act(
        window: HWND,
        message: u32,
        wide: WPARAM,
        long: LPARAM,
    ) -> LRESULT {
        if message != WM_PAINT {
            // SAFETY: what the system called with.
            return unsafe { DefWindowProcW(window, message, wide, long) };
        }
        // SAFETY: painting the window the system asked to be painted.
        unsafe {
            let mut room = RECT::default();
            let _ = GetClientRect(window, &mut room);
            let third = room.right / 3;
            let mut paint = PAINTSTRUCT::default();
            let on = BeginPaint(window, &mut paint);
            let bar = |color: u32, left: i32, right: i32| {
                let brush = CreateSolidBrush(COLORREF(color));
                let place = RECT {
                    left,
                    top: 0,
                    right,
                    bottom: room.bottom,
                };
                FillRect(on, &place, brush);
                let _ = DeleteObject(brush.into());
            };
            // Blue, green and red from the top byte down.
            let first = if GetWindowLongPtrW(window, GWLP_USERDATA) == 0 {
                0x00_00ff
            } else {
                0xff_0000
            };
            bar(first, 0, third);
            bar(0x00_ff00, third, 2 * third);
            bar(0x00_0000, 2 * third, room.right);
            for at in (2 * third..room.right).step_by(2) {
                bar(0xff_ffff, at, at + 1);
            }
            let _ = EndPaint(window, &paint);
        }
        LRESULT(0)
    }

    impl Window {
        pub(crate) fn show(title: &str, width: i32, height: i32) -> Self {
            // SAFETY: a window of this thread's own.
            let window = unsafe {
                let module = GetModuleHandleW(None).unwrap();
                // Another test may have made the class.
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(act),
                    hInstance: module.into(),
                    lpszClassName: w!("yapfast-test"),
                    hIcon: LoadIconW(None, IDI_WARNING).unwrap(),
                    ..Default::default()
                });
                let window = CreateWindowExW(
                    WS_EX_NOACTIVATE,
                    w!("yapfast-test"),
                    &HSTRING::from(title),
                    WS_POPUP,
                    0,
                    0,
                    width,
                    height,
                    None,
                    None,
                    Some(module.into()),
                    None,
                )
                .unwrap();
                let how = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
                SetWindowPos(window, Some(HWND_BOTTOM), 0, 0, 0, 0, how).unwrap();
                window
            };
            let shown = Self(window);
            shown.pump();
            shown
        }

        pub(crate) fn id(&self) -> u64 {
            self.0.0 as usize as u64
        }

        /// Answers what the system asks of it, on the thread that showed it.
        pub(crate) fn pump(&self) {
            // SAFETY: this thread's own messages.
            unsafe {
                let mut message = MSG::default();
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&message);
                }
            }
        }

        pub(crate) fn turn_blue(&self) {
            // SAFETY: this thread's own window.
            unsafe {
                SetWindowLongPtrW(self.0, GWLP_USERDATA, 1);
                let _ = InvalidateRect(Some(self.0), None, true);
            }
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            // SAFETY: this thread's own window.
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    /// A window as another program's: this test binary's, run again. It turns
    /// blue once told.
    pub(crate) struct Elsewhere {
        pub(crate) id: u64,
        program: std::process::Child,
    }

    impl Elsewhere {
        pub(crate) fn show() -> Self {
            use std::io::BufRead as _;
            let mut program = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["shows_a_window_to_another_test", "--ignored", "--nocapture"])
                .env("YAPFAST_TEST_WINDOW", "1")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let id = std::io::BufReader::new(program.stdout.take().unwrap())
                .lines()
                .map_while(Result::ok)
                .find_map(|line| line.strip_prefix("window ")?.parse().ok())
                .expect("it shows one");
            Self { id, program }
        }

        pub(crate) fn turn_blue(&mut self) {
            use std::io::Write as _;
            // Told already, it's gone from its end.
            let _ = writeln!(self.program.stdin.as_mut().unwrap(), "blue");
        }
    }

    impl Drop for Elsewhere {
        fn drop(&mut self) {
            let _ = self.program.kill();
            let _ = self.program.wait();
        }
    }

    /// Not a test: the other program of [`Elsewhere`].
    #[test]
    #[ignore = "run by another test"]
    fn shows_a_window_to_another_test() {
        if std::env::var_os("YAPFAST_TEST_WINDOW").is_none() {
            return;
        }
        let window = Window::show("Gabbro test window", 960, 540);
        println!("\nwindow {}", window.id());
        let (told, tell) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
            let _ = told.send(());
        });
        let started = std::time::Instant::now();
        while started.elapsed() < std::time::Duration::from_secs(20) {
            window.pump();
            if tell.try_recv().is_ok() {
                window.turn_blue();
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::{
        decode::Decoder,
        encode::{CardEncoder, Effort},
    };
    use yapfast_discord::rtp::Codec;

    /// Films a window of its own, has NVIDIA's encoder make a stream of it in
    /// each codec, at its size and smaller, decodes that, and looks for the
    /// window's colours where they were.
    #[test]
    #[ignore = "needs an NVIDIA card and a desktop, on which it shows a window under the others"]
    fn what_the_card_encodes_has_the_windows_colours() {
        let shown = test_window::Window::show("Gabbro card test", 960, 540);
        let card = Card::nvidia().unwrap();
        let source = Source::Window(shown.id());
        let every = Duration::from_millis(16);
        let mut capture = Capture::start(&card, &source, false, every, SHARED).unwrap();
        let started = Instant::now();
        let picture = loop {
            shown.pump();
            if let Some(picture) = capture.next(&card).unwrap() {
                break picture;
            }
            assert!(started.elapsed() < Duration::from_secs(3), "no picture came");
            std::thread::sleep(Duration::from_millis(5));
        };
        eprintln!("the first picture after {:?}", started.elapsed());
        assert_eq!(picture.size, (960, 540));
        for codec in [Codec::H264, Codec::H265] {
            for (width, height) in [(960u32, 540u32), (640, 360)] {
                let started = Instant::now();
                let mut encoder =
                    CardEncoder::new(&card, picture.size, codec, (width, height), 60, 4000, Effort::High)
                        .unwrap();
                let opened = started.elapsed();
                let mut decoder = Decoder::new(codec).unwrap();
                let (mut seen, mut bytes, mut longest) = (None, 0, Duration::ZERO);
                for index in 0..30 {
                    let started = Instant::now();
                    let new = (index == 0).then_some(&picture);
                    let frame = encoder.encode(&card, new, index == 0).unwrap();
                    if index > 0 {
                        longest = longest.max(started.elapsed());
                    }
                    let Some(frame) = frame else { continue };
                    bytes += frame.data.len();
                    if let Some(decoded) = decoder.decode(&frame.data).unwrap() {
                        assert_eq!((decoded.width, decoded.height), (width, height));
                        let mut rgba = vec![0; (width * height * 4) as usize];
                        decoded.to_rgba(&mut rgba);
                        seen = Some(rgba);
                    }
                }
                let rgba = seen.expect("the stream decodes");
                let at = |x: u32, y: u32| {
                    let at = ((y * width + x) * 4) as usize;
                    [rgba[at], rgba[at + 1], rgba[at + 2]]
                };
                let near = |seen: [u8; 3], wanted: [u8; 3]| {
                    (0..3).all(|part| seen[part].abs_diff(wanted[part]) <= 6)
                };
                let (red, green) = (at(width / 6, height / 2), at(width / 2, height / 2));
                let stripes = (width * 5 / 6..width * 5 / 6 + 60)
                    .map(|x| at(x, height / 2)[1])
                    .collect::<Vec<_>>();
                eprintln!(
                    "{codec:?} at {width}x{height}: red {red:?}, green {green:?}, stripes {} to {}, {bytes} bytes, opened in {opened:?}, a frame took up to {longest:?}",
                    stripes.iter().min().unwrap(),
                    stripes.iter().max().unwrap(),
                );
                assert!(near(red, [255, 0, 0]), "{red:?}");
                assert!(near(green, [0, 255, 0]), "{green:?}");
            }
        }
    }
}
