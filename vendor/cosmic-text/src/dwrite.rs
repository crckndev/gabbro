// SPDX-License-Identifier: MIT OR Apache-2.0

//! Yapfast port: glyphs drawn by DirectWrite, the way Chrome (Skia's
//! `SkScalerContext_DW`) has it draw them on Windows: ClearType's coverage at
//! a glyph's own subpixel place, one value a colour channel, or their mean
//! where text is drawn in one tone. The same engine at the same settings
//! gives the same pixels.

use std::collections::HashMap;
use std::sync::Mutex;

use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FACE_TYPE_CFF, DWRITE_FONT_FACE_TYPE_TRUETYPE,
    DWRITE_FONT_SIMULATIONS_NONE, DWRITE_GLYPH_OFFSET, DWRITE_GLYPH_RUN, DWRITE_MATRIX,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
    DWRITE_TEXTURE_CLEARTYPE_3x1, DWriteCreateFactory, IDWriteFactory, IDWriteFactory5,
    IDWriteFontFace, IDWriteInMemoryFontFileLoader,
};
use windows::core::{IUnknown, Interface};

use swash::scale::image::{Content, Image};
use swash::scale::Source;
use swash::zeno::Placement;

/// The largest font file handed over: the interface's own, not an emoji or
/// CJK font of many megabytes, which DirectWrite would copy.
const MOST_BYTES: usize = 4 << 20;

struct Engine {
    factory: IDWriteFactory5,
    loader: IDWriteInMemoryFontFileLoader,
    /// By where the font's bytes are and which of the file's faces it is;
    /// none for one DirectWrite doesn't take.
    faces: HashMap<(usize, u32), Option<IDWriteFontFace>>,
}

// DirectWrite's shared factory and what it makes are free-threaded.
unsafe impl Send for Engine {}

static ENGINE: Mutex<Option<Option<Engine>>> = Mutex::new(None);

impl Engine {
    fn start() -> Option<Self> {
        // SAFETY: plain COM calls; every pointer handed over outlives them.
        unsafe {
            let factory: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            let loader = factory.CreateInMemoryFontFileLoader().ok()?;
            factory.RegisterFontFileLoader(&loader).ok()?;
            Some(Self { factory, loader, faces: HashMap::new() })
        }
    }

    fn face(&mut self, data: &[u8], index: u32) -> Option<IDWriteFontFace> {
        let key = (data.as_ptr() as usize, index);
        if let Some(face) = self.faces.get(&key) {
            return face.clone();
        }
        // SAFETY: the loader copies the bytes as no owner is named.
        let face = (data.len() <= MOST_BYTES)
            .then(|| unsafe {
                let base: IDWriteFactory = self.factory.cast().ok()?;
                let file = self
                    .loader
                    .CreateInMemoryFontFileReference(
                        &base,
                        data.as_ptr().cast(),
                        data.len() as u32,
                        None::<&IUnknown>,
                    )
                    .ok()?;
                let kind = if data.starts_with(b"OTTO") {
                    DWRITE_FONT_FACE_TYPE_CFF
                } else {
                    DWRITE_FONT_FACE_TYPE_TRUETYPE
                };
                self.factory
                    .CreateFontFace(kind, &[Some(file)], index, DWRITE_FONT_SIMULATIONS_NONE)
                    .ok()
            })
            .flatten();
        self.faces.insert(key, face.clone());
        face
    }
}

/// `glyph` of the font at `size` pixels, `(x, y)` of a pixel past its place;
/// a colour channel each with `lcd`, else their mean. None when DirectWrite
/// can't.
pub(crate) fn image(
    data: &[u8],
    index: u32,
    glyph: u16,
    size: f32,
    (x, y): (f32, f32),
    slant: bool,
    lcd: bool,
) -> Option<Image> {
    let mut engine = ENGINE.lock().ok()?;
    let engine = engine.get_or_insert_with(Engine::start).as_mut()?;
    let face = engine.face(data, index)?;
    let (advance, offset) = (0.0f32, DWRITE_GLYPH_OFFSET::default());
    let run = DWRITE_GLYPH_RUN {
        fontFace: std::mem::ManuallyDrop::new(Some(face.clone())),
        fontEmSize: size,
        glyphCount: 1,
        glyphIndices: &glyph,
        glyphAdvances: &advance,
        glyphOffsets: &offset,
        isSideways: false.into(),
        bidiLevel: 0,
    };
    // Chrome's made-up italic leans a quarter.
    let place = DWRITE_MATRIX {
        m11: 1.0,
        m12: 0.0,
        m21: if slant { 0.25 } else { 0.0 },
        m22: 1.0,
        dx: x,
        dy: y,
    };
    // SAFETY: the run's pointers live through the call, and the texture is
    // the size of the bounds asked for.
    let result = unsafe {
        let base: IDWriteFactory = engine.factory.cast().ok()?;
        let made = base.CreateGlyphRunAnalysis(
            &run,
            1.0,
            Some(&place),
            DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
            DWRITE_MEASURING_MODE_NATURAL,
            0.0,
            0.0,
        );
        made.and_then(|analysis| {
            let bounds = analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_CLEARTYPE_3x1)?;
            let width = (bounds.right - bounds.left).max(0) as usize;
            let height = (bounds.bottom - bounds.top).max(0) as usize;
            let mut texels = vec![0u8; width * height * 3];
            if !texels.is_empty() {
                analysis.CreateAlphaTexture(DWRITE_TEXTURE_CLEARTYPE_3x1, &bounds, &mut texels)?;
            }
            Ok((bounds, width, height, texels))
        })
    };
    // The run borrowed the face.
    drop(std::mem::ManuallyDrop::into_inner(run.fontFace));
    let (bounds, width, height, texels) = result.ok()?;
    let data = if lcd {
        texels.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 0]).collect()
    } else {
        texels
            .chunks_exact(3)
            .map(|p| ((u16::from(p[0]) + u16::from(p[1]) + u16::from(p[2])) / 3) as u8)
            .collect()
    };
    Some(Image {
        source: Source::Outline,
        content: if lcd { Content::SubpixelMask } else { Content::Mask },
        placement: Placement {
            left: bounds.left,
            top: -bounds.top,
            width: width as u32,
            height: height as u32,
        },
        data,
    })
}
