//! Copy PDF content and its resources without resampling the background.

use super::{
    ExportPage, OutputPage, PageSize, png_stream, report, write_image,
};
use fastfill::correction::PageCorrection;
use fastfill::pdf_import::{PdfStage, open_pdf};
use fastfill::project::PageFilterSettings;
use hayro_write::hayro_syntax::object::{Array, Dict, Object};
use hayro_write::hayro_syntax::page::Page;
use hayro_write::{ChunkSettings, ExtractionQuery};
use pdf_writer::{Filter, Pdf, Ref};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(super) struct Background {
    pub(super) object: Ref,
    pub(super) transform: [f32; 6],
}

pub(super) async fn extract(
    pages: &[ExportPage],
    document: &mut Pdf,
    ids: &mut Ref,
    byte_limit: usize,
    progress: &mut impl AsyncFnMut(usize, usize, PdfStage) -> bool,
) -> Result<Vec<OutputPage>, String> {
    let mut outputs: Vec<_> = pages.iter().map(OutputPage::flattened).collect();
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (slot, page) in pages.iter().enumerate() {
        if let Some(source) = &page.source_pdf
            && can_preserve(source.correction)
        {
            groups.entry(source.page.document).or_default().push(slot);
        }
    }
    for (done, slots) in groups.values().enumerate() {
        report(progress, done, groups.len(), PdfStage::Interpreting).await?;
        let source_at =
            |i: usize| pages[i].source_pdf.as_ref().expect("grouped PDF pages");
        let pdf = open_pdf(source_at(slots[0]).bytes.clone())
            .map_err(|error| error.to_string())?;
        let xref = pdf.xref();
        let catalog = xref.get::<Dict<'_>>(xref.root_id());
        // These settings are outside a page's content and resource graph.
        if xref.has_optional_content_groups()
            || catalog.is_some_and(|catalog| {
                catalog.get::<Object<'_>>(b"OutputIntents").is_some()
            })
        {
            continue;
        }
        let mut queries = Vec::new();
        let mut placements = Vec::new();
        for &slot in slots {
            let source = source_at(slot);
            let index = source.page.page_index;
            let page = pdf.pages().get(index).ok_or("PDF page is missing.")?;
            // Keep annotation and widget appearances via the raster path.
            if page.raw().get::<Object<'_>>(b"Annots").is_some()
                && page
                    .raw()
                    .get::<Array<'_>>(b"Annots")
                    .is_none_or(|array| array.raw_iter().next().is_some())
            {
                continue;
            }
            let crop = page.crop_box();
            let media = page.media_box();
            // Hayro's form box uses CropBox as written. Its renderer clips
            // to the media intersection instead, so keep that raster here.
            if crop.x0 < media.x0
                || crop.y0 < media.y0
                || crop.x1 > media.x1
                || crop.y1 > media.y1
            {
                continue;
            }
            if page.raw().get::<Object<'_>>(b"Contents").is_some()
                && page.page_stream().is_none()
            {
                return Err("PDF page content could not be decoded.".into());
            }
            let (size, transform) = placement(page, source.correction)?;
            if size.width <= 0.0 || size.height <= 0.0 {
                continue;
            }
            queries.push(ExtractionQuery::new_xobject(index));
            placements.push((slot, size, transform));
        }
        if queries.is_empty() {
            continue;
        }
        // Batch per document so copied pages keep shared fonts and images.
        let copy = |ids: &mut Ref| {
            hayro_write::extract(
                &pdf,
                Box::new(|| ids.bump()),
                ChunkSettings::default(),
                &queries,
            )
        };
        let mut next_id = *ids;
        #[cfg(not(target_arch = "wasm32"))]
        let copied =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                copy(&mut next_id)
            }))
            .map_err(|_| "Could not copy the original PDF page content.")?;
        #[cfg(target_arch = "wasm32")]
        let copied = copy(&mut next_id);
        let copied = copied.map_err(|_| "Could not copy the PDF pages.")?;
        let fits =
            document.len().saturating_add(copied.chunk.len()) <= byte_limit;
        for ((slot, size, transform), object) in
            placements.into_iter().zip(copied.root_refs)
        {
            let object = object.map_err(|_| "Could not copy a PDF page.")?;
            outputs[slot].size = size;
            if fits {
                outputs[slot].background =
                    Some(Background { object, transform });
            }
        }
        if fits {
            *ids = next_id;
            document.extend(&copied.chunk);
        }
    }
    Ok(outputs)
}

pub(super) fn can_preserve(correction: PageCorrection) -> bool {
    correction.filter == PageFilterSettings::default()
        && correction.brightness == 0
        && correction.crop.is_axis_aligned()
}

fn placement(
    page: &Page<'_>,
    correction: PageCorrection,
) -> Result<(PageSize, [f32; 6]), &'static str> {
    let unit = page.raw().get::<f32>(b"UserUnit").unwrap_or(1.0);
    let (width, height) = page.render_dimensions();
    let size = PageSize::new(width * unit, height * unit);
    if !size.width.is_finite()
        || !size.height.is_finite()
        || size.width <= 0.0
        || size.height <= 0.0
    {
        return Err("PDF page dimensions are invalid.");
    }
    // The copied form already includes the PDF's own crop and rotation.
    // The editor's crop starts at the top; PDF coordinates start at the bottom.
    let crop = correction.crop;
    let left = crop.top_left.x * size.width;
    let right = crop.bottom_right.x * size.width;
    let top = (1.0 - crop.top_left.y) * size.height;
    let bottom = (1.0 - crop.bottom_right.y) * size.height;
    let cropped = PageSize::new(right - left, top - bottom);
    let rotated = PageSize::new(cropped.height, cropped.width);
    Ok(match correction.rotation_quarter_turns.rem_euclid(4) {
        1 => (rotated, [0.0, -unit, unit, 0.0, -bottom, right]),
        2 => (cropped, [-unit, 0.0, 0.0, -unit, right, top]),
        3 => (rotated, [0.0, unit, -unit, 0.0, top, -left]),
        _ => (cropped, [unit, 0.0, 0.0, unit, -left, -bottom]),
    })
}

pub(super) fn write_alpha(
    document: &mut Pdf,
    ids: &mut Ref,
    pixels: &mut [u8],
    dimensions: (u32, u32),
) -> Result<Ref, String> {
    let mut alpha = Vec::with_capacity(pixels.len() / 4);
    for [r, g, b, a] in pixels.as_chunks_mut::<4>().0 {
        alpha.push(*a);
        if *a > 0 && *a < 255 {
            // tiny-skia screenshots use premultiplied color; PDF masks
            // expect independent color and alpha samples.
            let a = u32::from(*a);
            for channel in [r, g, b] {
                *channel = u8::try_from(
                    ((u32::from(*channel) * 255 + a / 2) / a).min(255),
                )
                .expect("clamped color");
            }
        }
    }
    let mask = ids.bump();
    let stream = png_stream(&alpha, dimensions, image::ExtendedColorType::L8)?;
    write_image(
        document,
        mask,
        dimensions,
        (&stream, true, Filter::FlateDecode),
        None,
    );
    Ok(mask)
}
