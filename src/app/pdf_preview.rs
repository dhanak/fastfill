//! A single worker renders the active PDF page and fills missing thumbnails.

use super::{FastFill, Message, pages::PdfRaster};
use fastfill::correction::{PageCorrection, correct_image};
use fastfill::geometry::Size;
use fastfill::pdf_import::{open_pdf, raster_pdf_page, thumbnail_dimensions};
use fastfill::project::PdfPageSource;
use iced::Task;
use iced::widget::image::Handle;
use image::RgbaImage;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Default)]
pub(super) struct PreviewQueue {
    running: Option<Job>,
}

struct Job {
    id: u64,
    page: Uuid,
    context: u64,
    request: Request,
}

#[derive(Clone)]
struct Request {
    source: PdfPageSource,
    bytes: Arc<Vec<u8>>,
    size: (u32, u32),
    correction: PageCorrection,
    main: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Ready {
    raster: Option<PdfRaster>,
    thumbnail: Handle,
}

pub(super) fn waiting(state: &FastFill) -> bool {
    state
        .pages
        .current()
        .pdf()
        .is_some_and(|pdf| pdf.raster.is_none())
}

pub(super) fn schedule(state: &mut FastFill) -> Task<Message> {
    if state.pdf_preview.running.is_some()
        || !state.project.is_idle()
        || state.page_editor.is_open()
    {
        return Task::none();
    }
    let active = state.pages.current();
    let main = active
        .pdf()
        .is_some_and(|pdf| pdf.raster.is_none() && pdf.error.is_none());
    let page = if main {
        Some(active)
    } else {
        state
            .pages
            .iter()
            .find(|p| p.pdf().is_some_and(|pdf| pdf.thumbnail.is_none()))
    };
    let Some(page) = page else {
        return Task::none();
    };
    let Some(pdf) = page.pdf() else {
        return Task::none();
    };
    let source = pdf.reference;
    let Some(bytes) = state.pages.pdf_sources.get(&source.document) else {
        return Task::none();
    };
    let request = Request {
        source,
        bytes: bytes.clone(),
        size: (
            u32::try_from(page.metadata.source_pixel_width)
                .expect("validated PDF width"),
            u32::try_from(page.metadata.source_pixel_height)
                .expect("validated PDF height"),
        ),
        correction: PageCorrection::from(&page.metadata),
        main,
    };
    let id = state.project.request_id();
    state.pdf_preview.running = Some(Job {
        id,
        page: page.metadata.id,
        context: page.annotations.page_context(),
        request: request.clone(),
    });
    Task::perform(run(request), move |result| {
        Message::PdfPreviewReady(id, result)
    })
}

pub(super) fn finish(
    state: &mut FastFill,
    id: u64,
    result: &Result<Ready, String>,
) {
    if state
        .pdf_preview
        .running
        .as_ref()
        .is_none_or(|job| job.id != id)
    {
        return;
    }
    let job = state.pdf_preview.running.take().unwrap();
    if !state
        .pages
        .pdf_sources
        .get(&job.request.source.document)
        .is_some_and(|bytes| Arc::ptr_eq(bytes, &job.request.bytes))
    {
        return;
    }
    let active = state.pages.current().metadata.id == job.page;
    let Some(page) = state.pages.by_id_mut(job.page) else {
        return;
    };
    if page.annotations.page_context() != job.context {
        return;
    }
    let Some(pdf) = page
        .pdf_mut()
        .filter(|pdf| pdf.reference == job.request.source)
    else {
        return;
    };
    match result {
        Ok(preview) => {
            pdf.thumbnail = Some(Ok(preview.thumbnail.clone()));
            if active && job.request.main {
                pdf.raster.clone_from(&preview.raster);
                pdf.error = None;
            }
        }
        Err(error) => {
            if job.request.main {
                if active {
                    pdf.error = Some(error.clone());
                }
            } else {
                pdf.thumbnail = Some(Err(error.clone()));
            }
        }
    }
}

async fn run(request: Request) -> Result<Ready, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let (sender, receiver) = iced::futures::channel::oneshot::channel();
        std::thread::Builder::new()
            .name("fastfill-pdf-preview".into())
            .spawn(move || {
                let _ = sender.send(build(&request));
            })
            .map_err(|error| format!("Could not start PDF preview: {error}"))?;
        receiver.await.map_err(|_| "PDF preview worker stopped.")?
    }
    #[cfg(target_arch = "wasm32")]
    {
        crate::browser_progress::yield_for_paint().await;
        build(&request)
    }
}

fn build(request: &Request) -> Result<Ready, String> {
    let pdf = open_pdf(request.bytes.clone()).map_err(|e| e.to_string())?;
    let dimensions = if request.main {
        request.size
    } else {
        thumbnail_dimensions(request.size)
    };
    let source = raster_pdf_page(&pdf, request.source.page_index, dimensions)
        .map_err(|error| error.to_string())?;
    let corrected = if request.correction == PageCorrection::default() {
        None
    } else {
        Some(
            correct_image(&source, request.correction)
                .map_err(|error| error.to_string())?,
        )
    };
    let shown = corrected.as_ref().unwrap_or(&source);
    let (width, height) = thumbnail_dimensions(shown.dimensions());
    let thumbnail =
        rgba_handle(image::imageops::thumbnail(shown, width, height));
    #[allow(clippy::cast_precision_loss)]
    let size = Size::new(shown.width() as f32, shown.height() as f32);
    let raster = request.main.then(|| PdfRaster {
        original: rgba_handle(source),
        corrected: corrected.map(rgba_handle),
        size,
    });
    Ok(Ready { raster, thumbnail })
}

fn rgba_handle(pixels: RgbaImage) -> Handle {
    Handle::from_rgba(pixels.width(), pixels.height(), pixels.into_raw())
}

#[cfg(test)]
pub(super) fn resolve_pending(state: &mut FastFill) {
    let job = state
        .pdf_preview
        .running
        .as_ref()
        .expect("pending PDF preview");
    let message = Message::PdfPreviewReady(job.id, build(&job.request));
    let _ = super::controller::update(state, message);
}
