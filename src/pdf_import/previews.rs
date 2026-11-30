//! Bounded previews and single-page rendering for PDF-backed projects.

use super::{
    Affine, MAX_IMAGE_PIXELS, Pdf, PdfData, PdfImportError, PdfStage,
    RenderCache, error, fit_rasters, interpret_page, open_pdf, page_geometry,
    raster_pixels, report,
};

const PREVIEW_EDGE: u32 = 2_048;
const THUMBNAIL_EDGE: u32 = 160;

#[derive(Debug)]
pub struct PdfPreview {
    pub dimensions: (u32, u32),
    pub thumbnail: image::RgbaImage,
}

/// Prepare small thumbnails for a whole import, without creating page PNGs.
///
/// # Errors
/// Rejects invalid, unsupported, canceled or over-capacity imports.
pub async fn inspect_previews(
    data: impl Into<PdfData>,
    available: usize,
    mut progress: impl AsyncFnMut(usize, usize, PdfStage) -> bool,
) -> Result<Vec<PdfPreview>, PdfImportError> {
    report(&mut progress, 0, 0, PdfStage::Parsing).await?;
    let pdf = open_pdf(data)?;
    let count = pdf.pages().len();
    if count == 0 {
        return Err(error("PDF contains no pages."));
    }
    if count > available {
        return Err(PdfImportError(format!(
            "PDF has {count} pages; this project has room for {available}."
        )));
    }
    report(&mut progress, 0, count, PdfStage::Ready).await?;
    let mut output = Vec::with_capacity(count);
    for (index, page) in pdf.pages().iter().enumerate() {
        report(&mut progress, index, count, PdfStage::Interpreting).await?;
        let (width, height, _) = page_geometry(page)?;
        let (sizes, _) =
            fit_rasters(&[(width, height, 1.0)], MAX_IMAGE_PIXELS)?;
        let (width, height, _) = sizes[0];
        let dimensions = fit_edge(width, height, PREVIEW_EDGE);
        let thumbnail_size = thumbnail_dimensions(dimensions);
        let context = || {
            let cache = RenderCache::new();
            let scale = scale_to(page, thumbnail_size);
            interpret_page(page, index, &cache, thumbnail_size, scale)
        };
        let mut context = catch_renderer(context)?;
        report(&mut progress, index, count, PdfStage::Rasterizing).await?;
        let thumbnail = catch_renderer(|| Ok(raster_pixels(&mut context)))?;
        output.push(PdfPreview {
            dimensions,
            thumbnail,
        });
        report(&mut progress, index + 1, count, PdfStage::Ready).await?;
    }
    Ok(output)
}

/// Render one source page at the requested pixel dimensions.
///
/// # Errors
/// Rejects invalid geometry, dimensions, page references and renderer errors.
pub fn raster_pdf_page(
    pdf: &Pdf,
    index: usize,
    (width, height): (u32, u32),
) -> Result<image::RgbaImage, PdfImportError> {
    if width == 0
        || height == 0
        || u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS
    {
        return Err(error("PDF raster dimensions exceed the image limit."));
    }
    let page = pdf
        .pages()
        .get(index)
        .ok_or_else(|| error("PDF page is missing."))?;
    catch_renderer(|| {
        page_geometry(page)?;
        let cache = RenderCache::new();
        let dimensions = (width, height);
        let mut context = interpret_page(
            page,
            index,
            &cache,
            dimensions,
            scale_to(page, dimensions),
        )?;
        Ok(raster_pixels(&mut context))
    })
}

/// Render a source page at up to 300 DPI for the flattened export path.
///
/// # Errors
/// Returns the same errors as [`raster_pdf_page`].
pub fn raster_pdf_page_for_export(
    pdf: &Pdf,
    index: usize,
) -> Result<image::RgbaImage, PdfImportError> {
    let page = pdf
        .pages()
        .get(index)
        .ok_or_else(|| error("PDF page is missing."))?;
    let geometry = page_geometry(page)?;
    let (sizes, _) = fit_rasters(&[geometry], MAX_IMAGE_PIXELS)?;
    let (width, height, _) = sizes[0];
    raster_pdf_page(pdf, index, (width, height))
}

/// Bound a rail thumbnail's longest edge without enlarging it.
#[must_use]
pub fn thumbnail_dimensions((width, height): (u32, u32)) -> (u32, u32) {
    fit_edge(width, height, THUMBNAIL_EDGE)
}

fn fit_edge(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= edge {
        return (width, height);
    }
    let scale = |value| {
        let scaled =
            (u64::from(value) * u64::from(edge)).div_ceil(u64::from(longest));
        u32::try_from(scaled)
            .expect("scaled edge is bounded")
            .max(1)
    };
    (scale(width), scale(height))
}

fn scale_to(page: &super::Page<'_>, (width, height): (u32, u32)) -> Affine {
    let (pdf_width, pdf_height) = page.render_dimensions();
    Affine::scale_non_uniform(
        f64::from(width) / f64::from(pdf_width),
        f64::from(height) / f64::from(pdf_height),
    )
}

fn catch_renderer<T>(
    render: impl FnOnce() -> Result<T, PdfImportError>,
) -> Result<T, PdfImportError> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(render))
            .unwrap_or_else(|_| Err(error("PDF renderer failed.")))
    }
    #[cfg(target_arch = "wasm32")]
    render()
}
