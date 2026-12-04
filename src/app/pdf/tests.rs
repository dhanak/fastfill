use super::*;
use crate::app::controller::update;
use crate::app::project::Operation;
use crate::app::tests::annotated_page;
use crate::app::{FastFill, Message, PagePoint, PickPurpose, Pointer, Tool};
use fastfill::project::MAXIMUM_PAGES;
use iced::widget::image::Handle;

#[test]
fn replaces_only_an_empty_starter_and_preserves_import_order() {
    let mut state = FastFill::default();
    assert_eq!(state.pages.pdf_capacity(), MAXIMUM_PAGES);
    let id = begin(&mut state);
    complete(&mut state, id, 2);
    let first = state.pages.current().metadata.source_pdf.unwrap().document;
    assert_eq!(state.pages.active_index(), 0);
    assert!(state.project.is_dirty(&state.pages));
    let id = begin(&mut state);
    complete(&mut state, id, 2);
    let second = state.pages.current().metadata.source_pdf.unwrap().document;
    assert_eq!(
        state
            .pages
            .iter()
            .map(|page| {
                let source = page.metadata.source_pdf.unwrap();
                (source.document, source.page_index)
            })
            .collect::<Vec<_>>(),
        [(first, 0), (second, 0), (second, 1), (first, 1)]
    );
    assert_eq!(state.pages.active_index(), 1);
}

#[test]
fn keeps_an_annotated_starter_and_its_undo_history() {
    let mut state = annotated_page();
    let original = state.annotations().shapes().next().unwrap().clone();
    assert_eq!(state.pages.pdf_capacity(), MAXIMUM_PAGES - 1);
    let id = begin(&mut state);
    complete(&mut state, id, 1);
    assert_eq!(state.pages.len(), 2);
    assert_eq!(state.pages.active_index(), 1);
    let _ = update(&mut state, Message::SelectPage(0));
    assert_eq!(
        state.annotations().shapes().cloned().collect::<Vec<_>>(),
        [original]
    );
    assert!(state.annotations().can_undo());
}

#[test]
fn failure_and_cancel_leave_the_page_order_selection_and_history_unchanged() {
    let mut state = annotated_page();
    let identity = state.pages.identity();
    let id = begin(&mut state);
    let _ = update(&mut state, Message::PdfProgress(id, 1, 3));
    assert!(state.status.contains("1 of 3"));
    let _ =
        update(&mut state, Message::PdfImported(id, Err("Bad page".into())));
    assert!(state.status_is_error);
    assert_eq!(state.pages.identity(), identity);
    let id = begin(&mut state);
    let _ = update(&mut state, Message::CancelPdfImport);
    assert!(active(&state, id));
    let _ = update(&mut state, Message::ImportPdf);
    assert!(active(&state, id));
    complete(&mut state, id, 1);
    assert!(state.project.is_idle());
    assert_eq!(state.pages.identity(), identity);
    assert!(state.annotations().has_selection());
    assert!(state.annotations().can_undo());
    let current = begin(&mut state);
    complete(&mut state, id, 2);
    assert!(active(&state, current));
    assert_eq!(state.pages.identity(), identity);
    complete(&mut state, current, 1);
    assert_eq!(state.pages.len(), 2);
    assert!(state.pages.current().metadata.source_pdf.is_some());
}

#[test]
fn capacity_failure_is_atomic_and_ignores_empty_or_stale_results() {
    let mut state = FastFill::default();
    let id = begin(&mut state);
    complete(&mut state, id, MAXIMUM_PAGES);
    assert_eq!(state.pages.len(), MAXIMUM_PAGES);
    assert_eq!(state.pages.pdf_capacity(), 0);
    let identity = state.pages.identity();
    let _ = update(&mut state, Message::ImportPdf);
    assert!(state.project.is_idle());
    assert!(state.status_is_error);
    complete(&mut state, id, 1);
    assert_eq!(state.pages.identity(), identity);

    let mut state = annotated_page();
    let identity = state.pages.identity();
    let id = begin(&mut state);
    complete(&mut state, id, MAXIMUM_PAGES);
    assert!(state.status_is_error);
    assert_eq!(state.pages.identity(), identity);
    let id = begin(&mut state);
    complete(&mut state, id, 0);
    assert!(state.status_is_error);
    assert_eq!(state.pages.identity(), identity);
}

#[test]
fn importing_blocks_other_edits_and_releases_modifiers_correctly() {
    let mut state = annotated_page();
    let identity = state.pages.identity();
    let id = begin(&mut state);
    for message in [
        Message::Undo,
        Message::DeleteSelected,
        Message::NewProject,
        Message::AddPage,
        Message::SelectPage(0),
    ] {
        let _ = update(&mut state, message);
    }
    assert_eq!(state.pages.identity(), identity);
    assert!(matches!(
        state.project.operation,
        Operation::ImportingPdf { .. }
    ));
    let _ = update(&mut state, Message::PdfProgress(id + 1, 10, 20));
    assert!(!state.status.contains("10 of 20"));
    state.modifiers.square = true;
    let _ = update(
        &mut state,
        Message::ModifiersChanged(crate::app::DragModifiers::default()),
    );
    assert!(!state.modifiers.square);
    let _ = update(&mut state, Message::PdfImported(id, Ok(None)));
    assert!(state.project.is_idle());
    assert_eq!(state.pages.identity(), identity);
}

#[test]
fn pending_text_is_accepted_and_shapes_are_canceled_before_import() {
    let mut state = FastFill::default();
    let _ = update(&mut state, Message::SetTool(Tool::Text));
    let _ = update(
        &mut state,
        Message::DrawPressed(Pointer::Mouse, PagePoint::new(100.0, 100.0), 1.0),
    );
    crate::app::tests::paste_text(&mut state, "Keep me");
    let id = begin(&mut state);
    assert!(!state.annotations().has_text_edit());
    complete(&mut state, id, 1);
    assert_eq!(state.pages.len(), 2);
    let _ = update(&mut state, Message::SelectPage(0));
    assert_eq!(state.annotations().texts().next().unwrap().text, "Keep me");
    let _ = update(&mut state, Message::SetTool(Tool::Rectangle));
    let _ = update(
        &mut state,
        Message::DrawPressed(Pointer::Mouse, PagePoint::new(300.0, 300.0), 1.0),
    );
    let id = begin(&mut state);
    assert!(state.annotations().active_pointer().is_none());
    let _ = update(&mut state, Message::PdfImported(id, Ok(None)));
}

#[test]
fn import_does_not_override_another_modal_operation() {
    let mut state = annotated_page();
    let _ = update(&mut state, Message::AskDeletePage);
    let _ = update(&mut state, Message::ImportPdf);
    assert!(state.confirm_delete_page);
    assert!(state.project.is_idle());
    let _ = update(&mut state, Message::KeepPage);
    let _ = update(&mut state, Message::AddPage);
    assert!(matches!(
        state.image_picker,
        crate::app::ImagePicker::ConfirmReplace
    ));
    let _ = update(&mut state, Message::ImportPdf);
    assert!(state.project.is_idle());
    let _ = update(
        &mut state,
        Message::ImagePicked(PickPurpose::Replace, Ok(None)),
    );
}

#[test]
fn stage_progress_updates_within_one_page_and_ignores_stale_requests() {
    let mut state = FastFill::default();
    let id = begin(&mut state);
    let _ = update(
        &mut state,
        Message::PdfStage(id, 0, 1, PdfStage::Rasterizing),
    );
    assert!(state.status.contains("page 1 of 1: Rendering"));
    let Operation::ImportingPdf { progress, .. } = state.project.operation
    else {
        panic!("import must be pending")
    };
    assert!((progress - 0.5).abs() < f32::EPSILON);
    let _ = update(
        &mut state,
        Message::PdfStage(id + 1, 0, 1, PdfStage::Encoding),
    );
    assert!(state.status.contains("Rendering"));
}

#[test]
fn pdf_sources_and_annotations_survive_a_project_round_trip() {
    use crate::app::pages::Pages;
    use crate::app::project_io::{encode_snapshot, prepare_opened};
    use fastfill::project::{load_archive, save_archive};
    use std::io::Cursor;

    let source = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/samples/fastfill-camera-sample-form.pdf"
    ))
    .unwrap();
    let mut state = annotated_page();
    let id = begin(&mut state);
    let mut batch = prepare_test_batch(&source);
    batch.directory = Some(PathBuf::from("forms"));
    let original_size = batch.previews[0].dimensions;
    let _ = update(
        &mut state,
        Message::PdfImported(id, Ok(Some(Arc::new(batch)))),
    );
    assert_eq!(state.image_directory, Some(PathBuf::from("forms")));
    assert!(state.pages.current().original().is_none());
    super::super::pdf_preview::resolve_pending(&mut state);
    let _ = update(&mut state, Message::SetTool(Tool::Rectangle));
    let _ = update(
        &mut state,
        Message::DrawPressed(Pointer::Mouse, PagePoint::new(100.0, 100.0), 1.0),
    );
    let _ = update(
        &mut state,
        Message::DrawReleased(
            Pointer::Mouse,
            PagePoint::new(200.0, 200.0),
            false,
        ),
    );
    let identity = state.pages.identity();
    let archive = encode_snapshot(state.project_snapshot().unwrap()).unwrap();
    let mut damaged = archive.clone();
    damaged.project.pages[1]
        .source_pdf
        .as_mut()
        .unwrap()
        .page_index = 1;
    assert!(
        save_archive(&damaged, Cursor::new(Vec::new()))
            .unwrap_err()
            .to_string()
            .contains("PDF page reference")
    );
    let mut zip = Cursor::new(Vec::new());
    save_archive(&archive, &mut zip).unwrap();
    zip.set_position(0);
    let loaded = load_archive(zip).unwrap();
    assert_eq!(loaded.assets.len(), 1, "PDF preview PNG must not be saved");
    assert_eq!(loaded.project.schema_version, 3);
    assert!(loaded.project.pages[0].source_pdf.is_none());
    let reference = loaded.project.pages[1].source_pdf.unwrap();
    assert_eq!(reference.page_index, 0);
    assert_eq!(loaded.pdf_sources.len(), 1);
    assert_eq!(loaded.pdf_sources[&reference.document].as_slice(), source);
    let opened = prepare_opened(loaded, None, "form.docscan".into()).unwrap();
    state.pages = Pages::from_opened(&opened).unwrap();
    assert_eq!(state.pages.len(), 2);
    for (page, (id, _)) in state.pages.iter().zip(identity) {
        assert_eq!(page.metadata.id, id);
        assert_eq!(page.annotations.len(), 1);
        assert!(!page.annotations.can_undo());
    }
    let _ = update(&mut state, Message::SelectPage(1));
    assert!(state.pages.current().original().is_none());
    super::super::pdf_preview::resolve_pending(&mut state);
    assert_eq!(raster_dimensions(&state), original_size);
    assert_eq!(state.pages.current().size.width, 612.0);
    state.pages.delete_active();
    assert!(state.pages.pdf_sources.is_empty());
}

#[test]
fn larger_pdf_projects_keep_only_the_active_raster_and_regenerate_history() {
    use super::super::pdf_preview::resolve_pending;
    use fastfill::correction::PageCorrection;
    use fastfill::project::MAXIMUM_PROJECT_PIXELS;
    use pdf_writer::{Finish as _, Pdf, Rect, Ref};

    let mut pdf = Pdf::new();
    let mut refs = Ref::new(1);
    let catalog = refs.bump();
    let tree = refs.bump();
    let stream = refs.bump();
    let pages: Vec<_> = (0..24).map(|_| refs.bump()).collect();
    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree).kids(pages.iter().copied()).count(24);
    pdf.stream(stream, b"1 0 0 rg 0 0 72 144 re f");
    for page in pages {
        pdf.page(page)
            .parent(tree)
            .contents(stream)
            .media_box(Rect::new(0.0, 0.0, 72.0, 144.0))
            .finish();
    }
    let batch = prepare_test_batch(&pdf.finish());
    let mut state = FastFill::default();
    let id = begin(&mut state);
    let _ = update(
        &mut state,
        Message::PdfImported(id, Ok(Some(Arc::new(batch)))),
    );
    assert_eq!(state.pages.len(), 24);
    assert_eq!(
        state.pages.remaining_pixel_budget(false),
        MAXIMUM_PROJECT_PIXELS
    );
    assert!(
        state
            .pages
            .iter()
            .all(|p| p.original().is_none() && p.thumbnail().is_some())
    );

    let _ = update(&mut state, Message::SelectPage(23));
    resolve_pending(&mut state); // The first page's late result is stale.
    assert!(state.pages.iter().all(|p| p.original().is_none()));
    resolve_pending(&mut state);
    let (width, height) = raster_dimensions(&state);
    let rotated = Handle::from_rgba(
        height,
        width,
        [255, 0, 0, 255].repeat((width * height) as usize),
    );
    state
        .pages
        .current_mut()
        .accept_correction(
            PageCorrection {
                rotation_quarter_turns: 1,
                ..PageCorrection::default()
            },
            rotated,
        )
        .unwrap();
    assert!(state.pages.current().original().is_some());

    let _ = update(&mut state, Message::SelectPage(0));
    assert!(state.pages.iter().all(|p| p.original().is_none()));
    resolve_pending(&mut state);
    let _ = update(&mut state, Message::SelectPage(23));
    // The queue can have picked up the invalidated thumbnail while page 0
    // was active. It must still run the canvas job for the selected page.
    while state.pages.current().original().is_none() {
        resolve_pending(&mut state);
        assert!(state.pages.current().pdf().unwrap().error.is_none());
    }
    let _ = update(&mut state, Message::Undo);
    assert_eq!(state.pages.current().metadata.rotation_quarter_turns, 0);
    assert!(state.pages.current().original().is_none());
    resolve_pending(&mut state);
    assert_eq!(raster_dimensions(&state), (width, height));
    assert_eq!(
        state
            .pages
            .iter()
            .filter(|p| p.original().is_some())
            .count(),
        1
    );

    let snapshot = super::super::project_io::encode_snapshot(
        state.project_snapshot().unwrap(),
    )
    .unwrap();
    let archive = fastfill::project::save_archive(
        &snapshot,
        std::io::Cursor::new(Vec::new()),
    )
    .unwrap()
    .into_inner();
    let reopened = super::super::project_io::decode_project(
        std::io::Cursor::new(archive),
        None,
        "many-pages.docscan".into(),
    )
    .unwrap();
    assert_eq!(reopened.project.pages.len(), 24);
    assert!(reopened.images.iter().all(Option::is_none));
    assert_eq!(reopened.pdf_sources.len(), 1);
}

fn begin(state: &mut FastFill) -> u64 {
    let _ = update(state, Message::ImportPdf);
    let Operation::ImportingPdf { id, .. } = state.project.operation else {
        panic!("PDF import must be pending");
    };
    id
}

fn complete(state: &mut FastFill, id: u64, count: usize) {
    let batch = PdfBatch {
        previews: (0..count)
            .map(|_| PreparedPage {
                dimensions: (600, 900),
                thumbnail: Handle::from_rgba(1, 1, vec![255; 4]),
            })
            .collect(),
        source: Arc::new(Vec::new()),
        directory: None,
    };
    let _ = update(state, Message::PdfImported(id, Ok(Some(Arc::new(batch)))));
}

fn prepare_test_batch(source: &[u8]) -> PdfBatch {
    let source = Arc::new(source.to_vec());
    let previews = iced::futures::executor::block_on(inspect_previews(
        source.clone(),
        MAXIMUM_PAGES,
        async |_, _, _| true,
    ))
    .unwrap();
    PdfBatch {
        previews: prepare_pages(previews),
        source,
        directory: None,
    }
}

fn raster_dimensions(state: &FastFill) -> (u32, u32) {
    let Some(Handle::Rgba { width, height, .. }) =
        state.pages.current().original()
    else {
        panic!("expected a rendered PDF page");
    };
    (*width, *height)
}

#[test]
fn import_completion_reaches_its_owner_behind_a_foreground_panel() {
    let mut state = FastFill::default();
    let id = begin(&mut state);
    state.show_shortcuts = true;
    let _ = update(
        &mut state,
        Message::PdfImported(id, Err("Read failed.".into())),
    );
    assert!(state.project.is_idle());
    assert!(state.show_shortcuts);
    assert!(state.status.contains("Read failed"));
}
