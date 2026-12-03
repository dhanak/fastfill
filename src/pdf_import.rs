//! Bounded PDF page rasterization, independent of the GUI.

use crate::image_input::{ImageFormatKind, ImageInfo, MAX_IMAGE_PIXELS};
use hayro::hayro_interpret::{InterpreterSettings, util::TransformExt};
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::{LoadPdfError, Pdf, PdfData, object::Object};
use hayro::kurbo::Affine;
use hayro::vello_cpu::{
    Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit,
    color::palette::css::WHITE, peniko::ImageAlphaType,
};
use hayro::{RenderCache, RenderSettings, render_into};
use image::ImageEncoder;
use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Waker};

mod previews;
pub use previews::{
    PdfPreview, inspect_previews, raster_pdf_page, raster_pdf_page_for_export,
    thumbnail_dimensions,
};

pub const MAX_PDF_BYTES: usize = 100 * 1024 * 1024;
const MAX_PAGES: usize = 20;
const MAX_BATCH_PIXELS: u64 = 200_000_000;
const MAX_BATCH_BYTES: usize = 600 * 1024 * 1024;
pub const DEFAULT_PDF_DPI: u16 = 300;
const MINIMUM_PDF_DPI: u16 = 72;
type RasterPlan = (Vec<(u32, u32, f32)>, u16);

#[derive(Debug)]
pub struct PdfPageImage {
    pub bytes: Vec<u8>,
    pub info: ImageInfo,
    pub pixels: image::RgbaImage,
    /// Common import resolution; reduced when needed to fit the pixel budget.
    pub dpi: u16,
}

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

/// Rasterize a complete PDF batch. No partial result is returned.
///
/// `progress` receives `(completed, total)`, initially `(0, total)`. Return
/// false to cancel before rendering or between pages, including the last.
///
/// # Errors
/// Rejects invalid/unsupported PDFs, excessive pages or raster budgets,
/// renderer warnings/failures, and canceled imports. Input/output limits do
/// not sandbox the renderer's internal decompression or CPU consumption.
pub fn import_pdf(
    bytes: Vec<u8>,
    available: usize,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<Vec<PdfPageImage>, PdfImportError> {
    import_pdf_with_progress(bytes, available, |done, total, stage| {
        stage != PdfStage::Ready || progress(done, total)
    })
}

/// Rasterize with stage progress in addition to completed-page counts.
/// `Parsing` has an unknown total (zero); other stages refer to the next
/// page after `completed`. `Ready` reports initial/final page boundaries.
/// Return false to cancel at any stage boundary, never during a stage.
///
/// # Errors
/// Returns the same validation, rendering, and cancellation errors as
/// `import_pdf`.
pub fn import_pdf_with_progress(
    bytes: Vec<u8>,
    available: usize,
    progress: impl FnMut(usize, usize, PdfStage) -> bool,
) -> Result<Vec<PdfPageImage>, PdfImportError> {
    import_pdf_with_progress_limited(
        bytes,
        available,
        MAX_BATCH_PIXELS,
        progress,
    )
}

/// Rasterize within a caller's remaining project pixel budget.
///
/// # Errors
/// Returns the same errors as `import_pdf_with_progress`.
pub fn import_pdf_with_progress_limited(
    bytes: impl Into<PdfData>,
    available: usize,
    pixel_budget: u64,
    mut progress: impl FnMut(usize, usize, PdfStage) -> bool,
) -> Result<Vec<PdfPageImage>, PdfImportError> {
    let bytes = bytes.into();
    let render = || {
        let future = render_pdf(
            bytes,
            available,
            pixel_budget,
            async |done, total, stage| progress(done, total, stage),
        );
        // Synchronous callbacks are immediately ready. No executor or
        // blocking browser primitive is needed to drive this same pipeline.
        match std::pin::pin!(future)
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(result) => result,
            Poll::Pending => unreachable!("synchronous PDF progress yielded"),
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        // Renderer state is local to this transaction; discard it on panic.
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(render))
            .unwrap_or_else(|_| {
                Err(error("PDF renderer failed; import canceled."))
            })
    }
    #[cfg(target_arch = "wasm32")]
    render()
}

/// Rasterize cooperatively, awaiting progress before each processing stage.
/// The callback can yield to a browser repaint and then recheck cancellation.
/// No partial result is returned; individual stages remain synchronous.
///
/// # Errors
/// Returns the validation, rendering and cancellation errors of
/// `import_pdf_with_progress_limited`.
pub async fn import_pdf_with_progress_limited_async(
    bytes: impl Into<PdfData>,
    available: usize,
    pixel_budget: u64,
    progress: impl AsyncFnMut(usize, usize, PdfStage) -> bool,
) -> Result<Vec<PdfPageImage>, PdfImportError> {
    render_pdf(bytes.into(), available, pixel_budget, progress).await
}

async fn render_pdf(
    bytes: PdfData,
    available: usize,
    pixel_budget: u64,
    mut progress: impl AsyncFnMut(usize, usize, PdfStage) -> bool,
) -> Result<Vec<PdfPageImage>, PdfImportError> {
    validate_pdf_length(bytes.as_ref().len())?;
    report(&mut progress, 0, 0, PdfStage::Parsing).await?;
    let pdf = open_pdf(bytes)?;
    let count = pdf.pages().len();
    if count == 0 {
        return Err(error("PDF contains no pages."));
    }
    if count > available.min(MAX_PAGES) {
        return Err(PdfImportError(format!(
            "PDF has {count} pages; this project has room for {}.",
            available.min(MAX_PAGES)
        )));
    }
    let (sizes, dpi) = preflight(&pdf, pixel_budget.min(MAX_BATCH_PIXELS))?;
    report(&mut progress, 0, count, PdfStage::Ready).await?;
    let cache = RenderCache::new();
    let mut images = Vec::with_capacity(count);
    let mut total_bytes = 0;
    for (index, (page, (width, height, unit))) in
        pdf.pages().iter().zip(sizes).enumerate()
    {
        report(&mut progress, index, count, PdfStage::Interpreting).await?;
        let mut context = interpret_page(
            page,
            index,
            &cache,
            (width, height),
            Affine::scale(f64::from(dpi) / 72.0 * f64::from(unit)),
        )?;
        report(&mut progress, index, count, PdfStage::Rasterizing).await?;
        let pixels = raster_pixels(&mut context);
        report(&mut progress, index, count, PdfStage::Encoding).await?;
        let image = encode_page(pixels, dpi)?;
        total_bytes += image.bytes.len();
        if image.bytes.len() > MAX_PDF_BYTES || total_bytes > MAX_BATCH_BYTES {
            return Err(error(
                "Rendered PDF exceeds the image/archive byte limits.",
            ));
        }
        images.push(image);
        report(&mut progress, index + 1, count, PdfStage::Ready).await?;
    }
    Ok(images)
}

/// Parse a bounded PDF source without rendering it.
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

fn encode_page(
    pixels: image::RgbaImage,
    dpi: u16,
) -> Result<PdfPageImage, PdfImportError> {
    let (width, height) = pixels.dimensions();
    let mut bytes = Vec::new();
    // Use the existing codec's fast default, not the renderer's balanced
    // compression. Keep pixels for immediate display; do not decode PNG.
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(&pixels, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|reason| {
            PdfImportError(format!("Could not encode PDF page: {reason}"))
        })?;
    Ok(PdfPageImage {
        bytes,
        pixels,
        dpi,
        info: ImageInfo {
            width,
            height,
            format: ImageFormatKind::Png,
        },
    })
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

fn preflight(
    pdf: &Pdf,
    pixel_budget: u64,
) -> Result<RasterPlan, PdfImportError> {
    let pages = pdf
        .pages()
        .iter()
        .map(page_geometry)
        .collect::<Result<Vec<_>, _>>()?;
    fit_rasters(&pages, pixel_budget)
}

fn page_geometry(page: &Page<'_>) -> Result<(f32, f32, f32), PdfImportError> {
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
    // Missing Contents means blank paper; failed decoding does not.
    if page.raw().get::<Object<'_>>(b"Contents").is_some()
        && page.page_stream().is_none()
    {
        return Err(error("PDF page content could not be decoded."));
    }
    Ok((width, height, unit))
}

fn fit_rasters(
    pages: &[(f32, f32, f32)],
    pixel_budget: u64,
) -> Result<RasterPlan, PdfImportError> {
    let points = pages.iter().map(|&(width, height, _)| (width, height));
    let (sizes, dpi) = fit_raster_sizes(&points, pixel_budget).ok_or_else(|| {
        error("PDF exceeds the remaining project image budget even at 72 DPI.")
    })?;
    let sizes = sizes
        .into_iter()
        .zip(pages)
        .map(|((width, height), &(_, _, unit))| (width, height, unit))
        .collect();
    Ok((sizes, dpi))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_batches_lower_dpi_within_the_project_budget() {
        let pages = [(1190.64, 1683.12, 1.0); 9];
        let (sizes, dpi) = fit_rasters(&pages, MAX_BATCH_PIXELS).unwrap();
        assert_eq!(dpi, 239);
        let pixels = sizes
            .iter()
            .map(|&(w, h, _)| u64::from(w) * u64::from(h))
            .sum::<u64>();
        assert!(pixels <= MAX_BATCH_PIXELS);
        assert!(fit_rasters(&pages, 1).is_err());
    }
}
