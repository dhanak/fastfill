//! Whole-page output; share drawing code, never screenshot the live UI.

use super::render::draw_annotation;
use fastfill::annotations::{Annotations, OwnedAnnotation};
use fastfill::correction::PageCorrection;
use fastfill::geometry::{Rect, Size as PageSize, fit_contain};
use fastfill::image_input::MAX_IMAGE_PIXELS;
use fastfill::pdf_import::{
    MAX_PDF_BYTES, PdfStage, fit_raster_sizes, open_pdf,
    raster_pdf_page_for_export,
};
use fastfill::project::{CropQuad, MAXIMUM_PAGES, PdfPageSource};
use iced::advanced::Renderer as _;
use iced::advanced::graphics::geometry::Renderer as _;
use iced::advanced::renderer::Headless;
use iced::widget::{canvas, image::Handle};
use iced::{Color, Point, Rectangle, Renderer};
use image::ImageEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use pdf_writer::types::Predictor;
use pdf_writer::{Content, Filter, Name, Pdf, Ref};
use std::sync::Arc;

mod preserved;

const MAX_FLATTENED_PIXELS: u64 = 200_000_000;

pub(crate) struct ExportPage {
    size: PageSize,
    image: Option<Handle>,
    annotations: Vec<OwnedAnnotation>,
    source_pdf: Option<PdfSource>,
}

#[cfg_attr(test, derive(Clone))]
struct PdfSource {
    page: PdfPageSource,
    bytes: Arc<Vec<u8>>,
    correction: PageCorrection,
}

#[derive(Clone, Copy)]
struct OutputPage {
    size: PageSize,
    background: Option<preserved::Background>,
}

impl OutputPage {
    fn flattened(page: &ExportPage) -> Self {
        Self {
            size: page.size,
            background: None,
        }
    }
}

#[derive(Clone, Copy)]
struct Raster {
    dimensions: (u32, u32),
    scale: f32,
}

impl ExportPage {
    pub(crate) fn new(
        size: PageSize,
        image: Option<Handle>,
        annotations: &Annotations,
    ) -> Self {
        Self {
            size,
            image,
            annotations: annotations
                .ordered_annotations()
                .map(OwnedAnnotation::from)
                .collect(),
            source_pdf: None,
        }
    }

    pub(crate) fn with_pdf(
        mut self,
        source: PdfPageSource,
        bytes: Arc<Vec<u8>>,
        correction: PageCorrection,
    ) -> Self {
        self.source_pdf = Some(PdfSource {
            page: source,
            bytes,
            correction,
        });
        self
    }
}

pub(crate) fn may_retain_cropped_content(correction: PageCorrection) -> bool {
    correction.crop != CropQuad::default()
        && preserved::can_preserve(correction)
}

pub(crate) async fn export_pdf(
    pages: Vec<ExportPage>,
    lossless: bool,
    mut progress: impl AsyncFnMut(usize, usize, PdfStage) -> bool,
) -> Result<Vec<u8>, String> {
    export_with_limit(&pages, lossless, MAX_PDF_BYTES, &mut progress).await
}

enum ExportAttempt {
    Complete(Vec<u8>),
    TooLarge { retry_copy_limit: Option<usize> },
}

async fn export_with_limit(
    pages: &[ExportPage],
    lossless: bool,
    byte_limit: usize,
    progress: &mut impl AsyncFnMut(usize, usize, PdfStage) -> bool,
) -> Result<Vec<u8>, String> {
    if pages.is_empty() || pages.len() > MAXIMUM_PAGES {
        return Err("PDF export requires between 1 and 100 pages.".into());
    }
    let first =
        export_attempt(pages, lossless, byte_limit, byte_limit, progress)
            .await?;
    let result = match first {
        ExportAttempt::TooLarge {
            retry_copy_limit: Some(copy_limit),
        } => {
            export_attempt(pages, lossless, byte_limit, copy_limit, progress)
                .await?
        }
        result => result,
    };
    match result {
        ExportAttempt::Complete(bytes) => Ok(bytes),
        ExportAttempt::TooLarge { .. } => {
            Err("Exported PDF exceeds the 100 MiB limit.".into())
        }
    }
}

async fn export_attempt(
    pages: &[ExportPage],
    lossless: bool,
    byte_limit: usize,
    copy_limit: usize,
    progress: &mut impl AsyncFnMut(usize, usize, PdfStage) -> bool,
) -> Result<ExportAttempt, String> {
    let preserve = !lossless && pages.iter().any(|p| p.source_pdf.is_some());
    let mut document = Pdf::new();
    document.set_version(1, 7);
    let mut ids = Ref::new(1);
    let catalog = ids.bump();
    let tree = ids.bump();
    let page_ids: Vec<_> = pages.iter().map(|_| ids.bump()).collect();
    document.catalog(catalog).pages(tree);
    document
        .pages(tree)
        .kids(page_ids.iter().copied())
        .count(i32::try_from(pages.len()).expect("bounded page count"));
    let before_copy = document.len();
    let outputs = if preserve {
        preserved::extract(pages, &mut document, &mut ids, copy_limit, progress)
            .await?
    } else {
        pages.iter().map(OutputPage::flattened).collect()
    };
    let after_copy = document.len();
    let over_limit = |size| {
        (size > byte_limit).then(|| ExportAttempt::TooLarge {
            // Reserve the space already spent after copying on the retry.
            retry_copy_limit: (after_copy > before_copy)
                .then(|| byte_limit.saturating_sub(size - after_copy)),
        })
    };
    let sizes = raster_plan(pages, |i| {
        (outputs[i].size, outputs[i].background.is_some())
    })?;
    if !preserve {
        report(progress, 0, pages.len(), PdfStage::Rasterizing).await?;
    }
    let mut renderer = None;
    for (index, ((page, raster), output)) in
        pages.iter().zip(sizes).zip(outputs).enumerate()
    {
        let OutputPage { size, background } = output;
        if index > 0 || preserve {
            report(progress, index, pages.len(), PdfStage::Rasterizing).await?;
        }
        let image = if let Some(raster) = raster {
            if renderer.is_none() {
                renderer = Some(new_renderer().await?);
            }
            let renderer = renderer.as_mut().expect("initialized above");
            let dimensions = raster.dimensions;
            let mut pixels =
                draw_raster(renderer, page, raster, background.is_some())?;
            report(progress, index, pages.len(), PdfStage::Encoding).await?;
            let image = ids.bump();
            let mask = if background.is_some() {
                Some(preserved::write_alpha(
                    &mut document,
                    &mut ids,
                    &mut pixels,
                    dimensions,
                )?)
            } else {
                None
            };
            let (compressed, gray, filter) =
                image_stream(pixels, dimensions, lossless || mask.is_some())?;
            write_image(
                &mut document,
                image,
                dimensions,
                (&compressed, gray, filter),
                mask,
            );
            Some(image)
        } else {
            None
        };
        write_page(
            &mut document,
            page_ids[index],
            tree,
            ids.bump(),
            size,
            background,
            image,
        );
        if let Some(result) = over_limit(document.len()) {
            return Ok(result);
        }
        report(progress, index + 1, pages.len(), PdfStage::Ready).await?;
    }
    let bytes = document.finish();
    Ok(over_limit(bytes.len()).unwrap_or(ExportAttempt::Complete(bytes)))
}

fn raster_plan(
    pages: &[ExportPage],
    output: impl Fn(usize) -> (PageSize, bool),
) -> Result<Vec<Option<Raster>>, String> {
    let targets = pages
        .iter()
        .enumerate()
        .map(|(index, page)| {
            let (size, preserved) = output(index);
            if preserved && page.annotations.is_empty() {
                return Ok(None);
            }
            // Fit the editor aspect within the PDF page; embedding spans it.
            let fit = fit_contain(
                page.size,
                Rect::new(0.0, 0.0, size.width, size.height),
            )
            .ok_or("PDF page dimensions are invalid.")?
            .page_rect();
            let raster_size = PageSize::new(
                fit.width.min(size.width),
                fit.height.min(size.height),
            );
            Ok(Some((raster_size, preserved)))
        })
        .collect::<Result<Vec<_>, &str>>()?;
    let flattened =
        targets.iter().flatten().filter_map(|&(size, preserved)| {
            (!preserved).then_some((size.width, size.height))
        });
    let (sizes, flattened_dpi) =
        fit_raster_sizes(&flattened, MAX_FLATTENED_PIXELS).ok_or(
            "Flattened PDF pages exceed raster limits even at 72 DPI.",
        )?;
    let mut sizes = sizes.into_iter();
    pages
        .iter()
        .zip(targets)
        .map(|(page, target)| {
            let Some((size, preserved)) = target else {
                return Ok(None);
            };
            let (dimensions, dpi) = if preserved {
                let (overlays, dpi) = fit_raster_sizes(
                    &std::iter::once((size.width, size.height)),
                    MAX_IMAGE_PIXELS,
                )
                .ok_or("Annotation overlay exceeds raster limits at 72 DPI.")?;
                (overlays[0], dpi)
            } else {
                (sizes.next().expect("planned flattened page"), flattened_dpi)
            };
            Ok(Some(Raster {
                dimensions,
                scale: size.width / page.size.width * (f32::from(dpi) / 72.0),
            }))
        })
        .collect()
}

fn write_page(
    document: &mut Pdf,
    page: Ref,
    tree: Ref,
    stream: Ref,
    size: PageSize,
    background: Option<preserved::Background>,
    image: Option<Ref>,
) {
    use pdf_writer::Finish as _;

    let source_name = Name(b"Source");
    let image_name = Name(b"Image");
    let mut output = document.page(page);
    output.parent(tree).media_box(pdf_writer::Rect::new(
        0.0,
        0.0,
        size.width,
        size.height,
    ));
    output.contents(stream);
    let mut content = Content::new();
    {
        let mut resources = output.resources();
        let mut objects = resources.x_objects();
        if let Some(source) = background {
            objects.pair(source_name, source.object);
            content
                .save_state()
                .rect(0.0, 0.0, size.width, size.height)
                .clip_nonzero()
                .end_path()
                .transform(source.transform)
                .x_object(source_name)
                .restore_state();
        }
        if let Some(image) = image {
            objects.pair(image_name, image);
            content.transform([size.width, 0.0, 0.0, size.height, 0.0, 0.0]);
            content.x_object(image_name);
        }
    }
    output.finish();
    document.stream(stream, &content.finish());
}

fn write_image(
    document: &mut Pdf,
    id: Ref,
    dimensions: (u32, u32),
    (compressed, gray, filter): (&[u8], bool, Filter),
    mask: Option<Ref>,
) {
    let width = i32::try_from(dimensions.0).expect("bounded raster width");
    let mut image = document.image_xobject(id, compressed);
    image
        .width(width)
        .height(i32::try_from(dimensions.1).expect("bounded raster height"))
        .bits_per_component(8)
        .filter(filter);
    if gray {
        image.color_space().device_gray();
    } else {
        image.color_space().device_rgb();
    }
    if matches!(filter, Filter::FlateDecode) {
        image
            .decode_parms()
            .predictor(Predictor::PngOptimum)
            .colors(if gray { 1 } else { 3 })
            .bits_per_component(8)
            .columns(width);
    }
    if let Some(mask) = mask {
        image.s_mask(mask);
    }
}

fn image_stream(
    pixels: Vec<u8>,
    (width, height): (u32, u32),
    lossless: bool,
) -> Result<(Vec<u8>, bool, Filter), String> {
    // The software canvas has already composited onto opaque white.
    let gray = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .all(|pixel| pixel[0] == pixel[1] && pixel[1] == pixel[2]);
    let channels = if gray { 1 } else { 3 };
    let mut samples = Vec::with_capacity(pixels.len() / 4 * channels);
    for pixel in pixels.as_chunks::<4>().0 {
        samples.extend_from_slice(&pixel[..channels]);
    }
    drop(pixels);
    let color = if gray {
        image::ExtendedColorType::L8
    } else {
        image::ExtendedColorType::Rgb8
    };
    let stream = png_stream(&samples, (width, height), color)?;
    if !lossless {
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95)
            .encode(&samples, width, height, color)
            .map_err(|error| {
                format!("PDF image compression failed: {error}")
            })?;
        // Keep crisp line art lossless when it is smaller than JPEG.
        if jpeg.len() < stream.len() {
            return Ok((jpeg, gray, Filter::DctDecode));
        }
    }
    Ok((stream, gray, Filter::FlateDecode))
}

fn png_stream(
    samples: &[u8],
    (width, height): (u32, u32),
    color: image::ExtendedColorType,
) -> Result<Vec<u8>, String> {
    let mut png = Vec::new();
    PngEncoder::new_with_quality(
        &mut png,
        CompressionType::Default,
        FilterType::Adaptive,
    )
    .write_image(samples, width, height, color)
    .map_err(|error| format!("PDF image compression failed: {error}"))?;
    png_image_data(&png)
}

fn png_image_data(png: &[u8]) -> Result<Vec<u8>, String> {
    // Only parse our own PNG encoder output. Reuse its filtered image stream
    // directly: PDF supports PNG predictors, without decoding/recompressing.
    let mut chunks = &png[8..];
    let mut stream = Vec::new();
    while chunks.len() >= 12 {
        let length = usize::try_from(u32::from_be_bytes(
            chunks[..4].try_into().expect("four-byte chunk length"),
        ))
        .map_err(|_| "PDF image chunk is too large.")?;
        let (chunk, rest) = chunks
            .split_at_checked(length + 12)
            .ok_or("PDF image compression returned invalid data.")?;
        if &chunk[4..8] == b"IDAT" {
            stream.extend_from_slice(&chunk[8..length + 8]);
        }
        chunks = rest;
    }
    Ok(stream)
}

async fn report(
    progress: &mut impl AsyncFnMut(usize, usize, PdfStage) -> bool,
    done: usize,
    total: usize,
    stage: PdfStage,
) -> Result<(), String> {
    if progress(done, total, stage).await {
        Ok(())
    } else {
        Err("PDF export canceled.".into())
    }
}

async fn new_renderer() -> Result<Renderer, String> {
    <Renderer as Headless>::new(
        iced::Font::DEFAULT,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    )
    .await
    .ok_or_else(|| "PDF software renderer is unavailable.".into())
}

#[cfg(test)]
fn rasterize(
    renderer: &mut Renderer,
    page: &ExportPage,
    dimensions: (u32, u32),
) -> Result<Vec<u8>, String> {
    draw_raster(
        renderer,
        page,
        Raster {
            dimensions,
            scale: f32::from(fastfill::pdf_import::DEFAULT_PDF_DPI) / 72.0,
        },
        false,
    )
}

fn draw_raster(
    renderer: &mut Renderer,
    page: &ExportPage,
    raster: Raster,
    overlay: bool,
) -> Result<Vec<u8>, String> {
    // Draw in page points, just like the editor. DPI belongs to the output
    // transform, not font layout or underline thickness.
    let logical = iced::Size::new(page.size.width, page.size.height);
    let bounds = Rectangle::new(Point::ORIGIN, logical);
    renderer.reset(bounds);
    if !overlay {
        let mut frame = canvas::Frame::new(renderer, logical);
        frame.fill_rectangle(Point::ORIGIN, logical, Color::WHITE);
        let source = page
            .source_pdf
            .as_ref()
            .map(render_pdf_source)
            .transpose()?;
        if let Some(image) = source.as_ref().or(page.image.as_ref()) {
            frame.draw_image(bounds, image);
        }
        renderer.draw_geometry(frame.into_geometry());
    }
    let view = fit_contain(
        page.size,
        Rect::new(0.0, 0.0, page.size.width, page.size.height),
    )
    .ok_or("PDF page dimensions are invalid.")?;
    for annotation in &page.annotations {
        // Match the UI stack's explicit renderer layers, not only geometry:
        // the software backend otherwise batches all text above all paths.
        let mut frame = canvas::Frame::new(renderer, logical);
        draw_annotation(&mut frame, view, annotation.as_ref(), 1.0);
        let geometry = frame.into_geometry();
        renderer.with_layer(bounds, |renderer| {
            renderer.draw_geometry(geometry);
        });
    }
    let dimensions = raster.dimensions;
    let pixels = renderer.screenshot(
        iced::Size::new(dimensions.0, dimensions.1),
        raster.scale,
        if overlay {
            Color::TRANSPARENT
        } else {
            Color::WHITE
        },
    );
    if pixels.len()
        != usize::try_from(
            u64::from(dimensions.0) * u64::from(dimensions.1) * 4,
        )
        .map_err(|_| "PDF page buffer is too large.")?
    {
        return Err("PDF renderer returned an invalid page buffer.".into());
    }
    Ok(pixels)
}

fn render_pdf_source(source: &PdfSource) -> Result<Handle, String> {
    let pdf = open_pdf(source.bytes.clone()).map_err(|e| e.to_string())?;
    let pixels = raster_pdf_page_for_export(
        &pdf,
        source.page.page_index,
        source.correction,
    )
    .map_err(|error| error.to_string())?;
    Ok(Handle::from_rgba(
        pixels.width(),
        pixels.height(),
        pixels.into_raw(),
    ))
}

#[cfg(test)]
mod tests;
