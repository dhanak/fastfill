//! A single worker renders the active PDF page and fills missing thumbnails.

use super::{FastFill, Message};
use crate::picker::ImportedImage;
use fastfill::correction::{PageCorrection, correct_image};
use fastfill::geometry::Size;
use fastfill::image_input::{ImageFormatKind, ImageInfo};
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
    image: Option<ImportedImage>,
    thumbnail: Handle,
}

pub(super) fn waiting(state: &FastFill) -> bool {
    let page = state.pages.current();
    page.metadata.source_pdf.is_some() && page.image.is_none()
}

pub(super) fn schedule(state: &mut FastFill) -> Task<Message> {
    if state.pdf_preview.running.is_some()
        || !state.project.is_idle()
        || state.page_editor.is_open()
    {
        return Task::none();
    }
    let active = state.pages.current();
    let main = waiting(state) && active.pdf_preview_error.is_none();
    let page = if main {
        Some(active)
    } else {
        state.pages.iter().find(|p| {
            p.metadata.source_pdf.is_some() && p.pdf_thumbnail.is_none()
        })
    };
    let Some(page) = page else {
        return Task::none();
    };
    let Some(source) = page.metadata.source_pdf else {
        return Task::none();
    };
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
    if page.metadata.source_pdf != Some(job.request.source)
        || page.annotations.page_context() != job.context
    {
        return;
    }
    match result {
        Ok(preview) => {
            page.pdf_thumbnail = Some(Ok(preview.thumbnail.clone()));
            if active && job.request.main {
                page.image.clone_from(&preview.image);
                page.pdf_preview_error = None;
            }
        }
        Err(error) => {
            if job.request.main {
                if active {
                    page.pdf_preview_error = Some(error.clone());
                }
            } else {
                page.pdf_thumbnail = Some(Err(error.clone()));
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
    let image = request.main.then(|| ImportedImage {
        handle: rgba_handle(source),
        display: corrected.map(rgba_handle),
        name: format!("PDF page {}", request.source.page_index + 1),
        size,
        info: ImageInfo {
            width: dimensions.0,
            height: dimensions.1,
            format: ImageFormatKind::Png,
        },
        directory: None,
    });
    Ok(Ready { image, thumbnail })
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
