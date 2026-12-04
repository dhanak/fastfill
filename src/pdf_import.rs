//! Bounded PDF page rasterization, independent of the GUI.

use crate::image_input::MAX_IMAGE_PIXELS;
use hayro::hayro_interpret::{InterpreterSettings, util::TransformExt};
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::{LoadPdfError, Pdf, PdfData, object::Object};
use hayro::kurbo::Affine;
use hayro::vello_cpu::{
    Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit,
    color::palette::css::WHITE, peniko::ImageAlphaType,
};
use hayro::{RenderCache, RenderSettings, render_into};
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

mod previews;
pub use previews::{
    PdfPreview, inspect_previews, raster_pdf_page, raster_pdf_page_for_export,
    thumbnail_dimensions,
};

pub const MAX_PDF_BYTES: usize = 100 * 1024 * 1024;
pub const DEFAULT_PDF_DPI: u16 = 300;
const MINIMUM_PDF_DPI: u16 = 72;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfStage {
    Parsing,
    Interpreting,
    Rasterizing,
    Encoding,
    Ready,
}

#[derive(Debug)]
pub struct PdfImportError(String);

impl fmt::Display for PdfImportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for PdfImportError {}

/// Validate encoded length before reading/allocating a PDF file.
///
/// # Errors
/// Rejects empty files and files exceeding 100 MiB.
pub fn validate_pdf_length(length: usize) -> Result<(), PdfImportError> {
    if length == 0 || length > MAX_PDF_BYTES {
        return Err(error("PDF must be between 1 byte and 100 MiB."));
    }
    Ok(())
}

/// Convert physical page points to bounded, rounded-up 300-DPI pixels.
///
/// # Errors
/// Rejects nonpositive/nonfinite sizes, dimensions beyond the renderer's
/// 16-bit range, and pages exceeding 50 megapixels.
pub fn raster_size(
    width: f32,
    height: f32,
) -> Result<(u32, u32), PdfImportError> {
    raster_size_at(width, height, DEFAULT_PDF_DPI)
}

fn raster_size_at(
    width: f32,
    height: f32,
    dpi: u16,
) -> Result<(u32, u32), PdfImportError> {
    // Multiply before dividing: 792 * (300 / 72) rounds just above 3300.
    let dimensions = [
        f64::from(width) * f64::from(dpi) / 72.0,
        f64::from(height) * f64::from(dpi) / 72.0,
    ];
    if dimensions.iter().any(|value| {
        !value.is_finite()
            || *value <= 0.0
            || value.ceil() > f64::from(u16::MAX)
    }) {
        return Err(error("PDF page dimensions are invalid or too large."));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let [width, height] = dimensions.map(|value| value.ceil() as u32);
    if u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS {
        return Err(error("PDF page exceeds the 50-megapixel limit."));
    }
    Ok((width, height))
}

/// Parse a PDF source within the file size limit without rendering it.
///
/// # Errors
/// Rejects invalid, oversized or password-protected input.
pub fn open_pdf(bytes: impl Into<PdfData>) -> Result<Pdf, PdfImportError> {
    let bytes = bytes.into();
    validate_pdf_length(bytes.as_ref().len())?;
    let parse = || Pdf::new(bytes);
    #[cfg(not(target_arch = "wasm32"))]
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(parse))
        .map_err(|_| error("PDF parser failed."))?;
    #[cfg(target_arch = "wasm32")]
    let result = parse();
    result.map_err(|reason| match reason {
        LoadPdfError::Decryption(_) => {
            error("PDF needs a password or uses unsupported encryption.")
        }
        LoadPdfError::Invalid => error("PDF is damaged or invalid."),
    })
}

fn interpret_page<'a>(
    page: &'a Page<'a>,
    index: usize,
    cache: &RenderCache<'a>,
    (width, height): (u32, u32),
    scale: Affine,
) -> Result<RenderContext, PdfImportError> {
    check_page_stream(page)?;
    let warning = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&warning);
    let settings = InterpreterSettings {
        warning_sink: Arc::new(move |_| flag.store(true, Ordering::Relaxed)),
        ..InterpreterSettings::default()
    };
    // An explicit context keeps the rounded-up final row and column.
    let mut context = RenderContext::new(
        u16::try_from(width).map_err(|_| error("PDF page is too wide."))?,
        u16::try_from(height).map_err(|_| error("PDF page is too tall."))?,
    );
    render_into(
        page,
        cache,
        &settings,
        &RenderSettings::default(),
        &mut context,
        scale * page.initial_transform(true).to_kurbo(),
    );
    if warning.load(Ordering::Relaxed) {
        return Err(PdfImportError(format!(
            "PDF page {} has unsupported or damaged content.",
            index + 1
        )));
    }
    context.flush();
    Ok(context)
}

fn raster_pixels(context: &mut RenderContext) -> image::RgbaImage {
    let mut pixmap = Pixmap::new(context.width(), context.height());
    context.render_with(
        &mut pixmap,
        &mut Resources::default(),
        RasterizerSettings {
            target_init: TargetInit::Clear(WHITE),
            ..RasterizerSettings::default()
        },
    );
    image::RgbaImage::from_raw(
        u32::from(context.width()),
        u32::from(context.height()),
        pixmap.take_rgba8(ImageAlphaType::Alpha),
    )
    .expect("renderer dimensions match pixel storage")
}

async fn report(
    progress: &mut impl AsyncFnMut(usize, usize, PdfStage) -> bool,
    completed: usize,
    total: usize,
    stage: PdfStage,
) -> Result<(), PdfImportError> {
    if progress(completed, total, stage).await {
        Ok(())
    } else {
        Err(error("PDF import canceled."))
    }
}

fn page_geometry(page: &Page<'_>) -> Result<(f32, f32), PdfImportError> {
    let crop = page.intersected_crop_box();
    if !crop.width().is_finite()
        || !crop.height().is_finite()
        || crop.width() <= 0.0
        || crop.height() <= 0.0
    {
        return Err(error("PDF page crop bounds are invalid."));
    }
    let unit = page.raw().get::<f32>(b"UserUnit").unwrap_or(1.0);
    if !unit.is_finite() || unit <= 0.0 {
        return Err(error("PDF page unit is invalid."));
    }
    let (width, height) = page.render_dimensions();
    let (width, height) = (width * unit, height * unit);
    raster_size_at(width, height, MINIMUM_PDF_DPI)?;
    Ok((width, height))
}

fn check_page_stream(page: &Page<'_>) -> Result<(), PdfImportError> {
    // Missing Contents means blank paper; failed decoding does not.
    if page.raw().get::<Object<'_>>(b"Contents").is_some()
        && page.page_stream().is_none()
    {
        return Err(error("PDF page content could not be decoded."));
    }
    Ok(())
}

/// Find the highest common DPI from 72 to 300 that fits the raster limits.
/// Returns pixel dimensions in input order and the chosen DPI.
pub fn fit_raster_sizes(
    pages: &(impl Iterator<Item = (f32, f32)> + Clone),
    pixel_budget: u64,
) -> Option<(Vec<(u32, u32)>, u16)> {
    // Bounded search avoids rounding above the budget at the chosen DPI.
    for dpi in (MINIMUM_PDF_DPI..=DEFAULT_PDF_DPI).rev() {
        let sizes = pages
            .clone()
            .map(|(width, height)| raster_size_at(width, height, dpi))
            .collect::<Result<Vec<_>, _>>();
        if let Ok(sizes) = sizes {
            let pixels = sizes
                .iter()
                .map(|&(width, height)| u64::from(width) * u64::from(height))
                .sum::<u64>();
            if pixels <= pixel_budget {
                return Some((sizes, dpi));
            }
        }
    }
    None
}

fn error(message: &str) -> PdfImportError {
    PdfImportError(message.into())
}
