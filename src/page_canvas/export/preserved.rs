//! Copy PDF content and its resources without resampling the background.

use super::{ExportPage, PageSize, png_stream, write_image};
use fastfill::pdf_import::{MAX_PDF_BYTES, open_pdf};
use hayro_write::hayro_syntax::object::{Array, Dict, Object};
use hayro_write::{ChunkSettings, ExtractionQuery};
use pdf_writer::{Filter, Pdf, Ref};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(super) struct Background {
    pub(super) object: Ref,
    pub(super) size: PageSize,
    pub(super) unit: f32,
}

pub(super) fn extract(
    pages: &[ExportPage],
    document: &mut Pdf,
    ids: &mut Ref,
) -> Result<Vec<Option<Background>>, String> {
    let mut backgrounds = vec![None; pages.len()];
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (slot, page) in pages.iter().enumerate() {
        if let Some(source) = &page.source_pdf
            && source.correction
                == fastfill::correction::PageCorrection::default()
        {
            groups.entry(source.page.document).or_default().push(slot);
        }
    }
    for slots in groups.values() {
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
            let index = source_at(slot).page.page_index;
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
            let unit = page.raw().get::<f32>(b"UserUnit").unwrap_or(1.0);
            let (width, height) = page.render_dimensions();
            let size = PageSize::new(width * unit, height * unit);
            if !size.width.is_finite()
                || !size.height.is_finite()
                || size.width <= 0.0
                || size.height <= 0.0
            {
                return Err("PDF page dimensions are invalid.".into());
            }
            queries.push(ExtractionQuery::new_xobject(index));
            placements.push((slot, size, unit));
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
        #[cfg(not(target_arch = "wasm32"))]
        let copied =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                copy(ids)
            }))
            .map_err(|_| "Could not copy the original PDF page content.")?;
        #[cfg(target_arch = "wasm32")]
        let copied = copy(ids);
        let copied = copied.map_err(|_| "Could not copy the PDF pages.")?;
        for ((slot, size, unit), object) in
            placements.into_iter().zip(copied.root_refs)
        {
            let object = object.map_err(|_| "Could not copy a PDF page.")?;
            backgrounds[slot] = Some(Background { object, size, unit });
        }
        if document.len().saturating_add(copied.chunk.len()) > MAX_PDF_BYTES {
            return Err("Exported PDF exceeds the 100 MiB limit.".into());
        }
        document.extend(&copied.chunk);
    }
    Ok(backgrounds)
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
