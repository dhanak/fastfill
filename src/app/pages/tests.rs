use super::*;
use crate::app::controller::update;
use crate::app::rail::Event;
use crate::app::tests::{annotated_page, paste_text};
use crate::app::{PagePoint, Pointer, Tool, page_size};
use fastfill::geometry::Size as PageSize;
use iced::widget::image::Handle;

#[test]
fn pages_keep_independent_annotations_and_history_when_switched() {
    let mut state = annotated_image_page();
    let first = state.annotations().shapes().next().unwrap().clone();

    let _ = update(&mut state, Message::AddPage);
    let _ = update(
        &mut state,
        Message::ImagePicked(PickPurpose::Add, Ok(Some(test_image("two")))),
    );
    assert_eq!(state.pages.len(), 2);
    assert_eq!(state.pages.active_index(), 1);
    assert_eq!(
        state.annotations().shapes().cloned().collect::<Vec<_>>(),
        []
    );
    assert_eq!(state.annotations().tool(), Tool::Rectangle);

    let page = page_size(&state);
    state.annotations_mut().begin(
        Pointer::Mouse,
        PagePoint::new(100.0, 100.0),
        page,
    );
    state.annotations_mut().finish(
        Pointer::Mouse,
        PagePoint::new(200.0, 200.0),
        false,
    );
    let second = state.annotations().shapes().next().unwrap().clone();

    let _ = update(&mut state, Message::SelectPage(0));
    assert_eq!(
        state.annotations().shapes().cloned().collect::<Vec<_>>(),
        std::slice::from_ref(&first)
    );
    let _ = update(&mut state, Message::Undo);
    assert_eq!(
        state.annotations().shapes().cloned().collect::<Vec<_>>(),
        []
    );

    let _ = update(&mut state, Message::SelectPage(1));
    assert_eq!(
        state.annotations().shapes().cloned().collect::<Vec<_>>(),
        [second]
    );
    assert!(state.annotations().can_undo());
}

#[test]
fn page_buttons_and_drag_reorder_the_active_page() {
    let mut state = FastFill::default();
    for name in ["one", "two", "three"] {
        let _ = update(&mut state, Message::AddPage);
        let _ = update(
            &mut state,
            Message::ImagePicked(PickPurpose::Add, Ok(Some(test_image(name)))),
        );
    }
    assert_eq!(state.pages.names(), ["one.png", "two.png", "three.png"]);

    let _ = update(&mut state, Message::SelectPage(0));
    let _ = update(&mut state, Message::MovePageRight);
    assert_eq!(state.pages.names(), ["two.png", "one.png", "three.png"]);
    assert_eq!(state.pages.active_index(), 1);

    state.page_scroll = 0.0;
    let bounds = iced::Rectangle::with_size(iced::Size::new(
        super::super::rail::WIDTH - 16.0,
        600.0,
    ));
    let top = super::super::rail::page_top(&state, 1);
    let next = super::super::rail::page_top(&state, 2);
    let origin = iced::Rectangle::new(
        iced::Point::new(1.0, top + 6.0),
        iced::Size::new(130.0, next - top - 14.0),
    );
    let pointer = origin.position() + iced::Vector::new(19.0, 24.0);
    let target = iced::Point::new(20.0, next + 30.0);
    let _ = update(
        &mut state,
        Message::PageRail(Event::Start {
            index: 1,
            origin,
            pointer,
            bounds,
        }),
    );
    let _ = update(
        &mut state,
        Message::PageRail(Event::Move { pointer: target }),
    );
    let _ = update(
        &mut state,
        Message::PageRail(Event::Finish {
            pointer: Some(target),
        }),
    );
    assert_eq!(state.pages.names(), ["two.png", "three.png", "one.png"]);
    assert_eq!(state.pages.active_index(), 2);
}

#[test]
fn deleting_pages_requires_confirmation_and_keeps_one_blank_page() {
    let mut state = FastFill::default();
    let _ = update(&mut state, Message::AddPage);
    let _ = update(
        &mut state,
        Message::ImagePicked(PickPurpose::Add, Ok(Some(test_image("only")))),
    );

    let _ = update(&mut state, Message::AskDeletePage);
    assert!(state.confirm_delete_page);
    assert_eq!(state.pages.names(), ["only.png"]);
    let _ = update(&mut state, Message::KeepPage);
    assert!(!state.confirm_delete_page);

    let _ = update(&mut state, Message::AskDeletePage);
    let _ = update(&mut state, Message::ConfirmDeletePage);
    assert!(!state.confirm_delete_page);
    assert_eq!(state.pages.len(), 1);
    assert!(state.image().is_none());
    assert!(state.annotations().is_empty());
}

#[test]
fn first_image_requires_confirmation_before_replacing_an_annotated_blank() {
    let mut state = annotated_page();
    let original = state.annotations().shapes().next().unwrap().clone();
    let _ = update(&mut state, Message::AddPage);
    assert_eq!(state.image_picker, ImagePicker::ConfirmReplace);
    assert_eq!(state.pages.len(), 1);
    assert_eq!(
        state.annotations().shapes().cloned().collect::<Vec<_>>(),
        std::slice::from_ref(&original)
    );

    let _ = update(&mut state, Message::KeepPage);
    assert_eq!(
        state.annotations().shapes().cloned().collect::<Vec<_>>(),
        std::slice::from_ref(&original)
    );
    let _ = update(&mut state, Message::AddPage);
    let _ = update(&mut state, Message::ConfirmReplacePage);
    let _ = update(
        &mut state,
        Message::ImagePicked(PickPurpose::Replace, Ok(None)),
    );
    assert_eq!(
        state.annotations().shapes().cloned().collect::<Vec<_>>(),
        [original]
    );

    let _ = update(&mut state, Message::AddPage);
    let _ = update(&mut state, Message::ConfirmReplacePage);
    let _ = update(
        &mut state,
        Message::ImagePicked(
            PickPurpose::Replace,
            Ok(Some(test_image("first"))),
        ),
    );
    assert_eq!(state.pages.names(), ["first.png"]);
    assert!(state.annotations().is_empty());
}

#[test]
fn successful_import_remembers_the_folder_and_cancel_keeps_it() {
    let mut state = FastFill::default();
    let directory = std::path::PathBuf::from("forms");
    let mut image = test_image("first");
    image.directory = Some(directory.clone());
    let _ = update(&mut state, Message::AddPage);
    let _ = update(
        &mut state,
        Message::ImagePicked(PickPurpose::Add, Ok(Some(image))),
    );
    assert_eq!(state.image_directory.as_ref(), Some(&directory));
    let _ = update(&mut state, Message::AddPage);
    let _ =
        update(&mut state, Message::ImagePicked(PickPurpose::Add, Ok(None)));
    assert_eq!(state.image_directory.as_ref(), Some(&directory));
}

fn test_image(name: &str) -> ImportedImage {
    ImportedImage {
        handle: Handle::from_rgba(1, 1, vec![255; 4]),
        display: None,
        name: format!("{name}.png"),
        size: PageSize::new(600.0, 600.0),
        info: fastfill::image_input::ImageInfo {
            width: 600,
            height: 600,
            format: fastfill::image_input::ImageFormatKind::Png,
        },
        directory: None,
    }
}

#[test]
fn imports_reserve_corrected_pixels_reachable_through_redo() {
    use fastfill::project::{CropQuad, NormalizedPoint};
    let mut pages = Pages::default();
    let mut image = test_image("source");
    image.info.width = 10_000;
    image.info.height = 1_000;
    assert!(pages.add_image(image.clone()));
    let correction = PageCorrection {
        crop: CropQuad {
            top_left: NormalizedPoint { x: 0.0, y: 0.0 },
            top_right: NormalizedPoint { x: 0.9, y: 0.0 },
            bottom_right: NormalizedPoint { x: 1.0, y: 1.0 },
            bottom_left: NormalizedPoint { x: 0.1, y: 1.0 },
        },
        ..PageCorrection::default()
    };
    let (width, height) =
        corrected_dimensions(10_000, 1_000, correction).unwrap();
    // Test admission dimensions without allocating or rendering large pixels.
    pages
        .current_mut()
        .accept_correction(
            correction,
            Handle::from_rgba(width, height, vec![255; 4]),
        )
        .unwrap();
    assert!(pages.current_mut().history(false).unwrap());
    for _ in 0..18 {
        assert!(pages.add_image(image.clone()));
    }
    assert_eq!(
        pages.remaining_pixel_budget(false),
        20_000_000 - u64::from(width) * u64::from(height)
    );
    assert!(!pages.add_image(image.clone()));
    pages.select(0);
    assert!(pages.current_mut().history(true).unwrap());
    assert!(pages.current_mut().history(false).unwrap());
    pages
        .current_mut()
        .annotations
        .trim_history(64 * 1024 * 1024);
    pages.current_mut().prune_versions();
    assert_eq!(pages.remaining_pixel_budget(false), 10_000_000);
    assert!(pages.add_image(image));
}

#[test]
fn imports_check_encoded_bytes_and_metadata_before_changing_pages() {
    let mut pages = Pages::default();
    assert!(pages.add_image(test_image("original")));
    let page_bytes =
        serde_json::to_vec(&pages.current().metadata).unwrap().len() as u64;
    // Simulate a nearly full archive without allocating hundreds of MiB.
    let near_limit =
        MAXIMUM_ARCHIVE_CONTENT_BYTES - pages.header_bytes - page_bytes - 100;
    pages.current_mut().asset_bytes.take();
    pages.current_mut().asset_bytes.set(near_limit).unwrap();
    let identity = pages.identity();
    assert!(!pages.import_images(&[test_image("two"), test_image("three")]));
    assert!(pages.import_error().contains("600 MiB"));
    assert_eq!(pages.identity(), identity);
    assert!(!pages.add_image(test_image("two")));
    assert!(pages.import_error().contains("600 MiB"));
    assert_eq!(pages.names(), ["original.png"]);
    assert!(pages.replace_image(test_image("replacement")));
    assert_eq!(pages.names(), ["replacement.png"]);

    pages.header_bytes = MAXIMUM_MANIFEST_BYTES - page_bytes;
    assert!(!pages.add_image(test_image("two")));
    assert!(pages.import_error().contains("5 MiB"));
    assert_eq!(pages.names(), ["replacement.png"]);
}

#[test]
fn rejected_text_and_shape_edits_keep_content_and_redo() {
    let mut page = EditorPage::default();
    let empty_bytes = serde_json::to_vec(&page.metadata).unwrap().len() as u64;
    page.annotations
        .set_storage_budget(&page.metadata, empty_bytes + 1_000)
        .unwrap();
    let point = PagePoint::new(100.0, 100.0);
    page.annotations.set_tool(Tool::Text);
    assert!(page.annotations.begin_text(point, page.size, 1.0));
    assert!(
        page.annotations
            .update_text("Safe", PageSize::new(60.0, 30.0))
    );
    assert!(
        !page
            .annotations
            .update_text("x".repeat(2_000), PageSize::new(100.0, 30.0))
    );
    assert_eq!(page.annotations.text_preview().unwrap().text, "Safe");
    assert!(page.annotations.take_storage_rejection());
    assert!(page.annotations.accept_text());
    assert!(page.annotations.undo());
    page.annotations
        .set_storage_budget(&page.metadata, empty_bytes + 1)
        .unwrap();
    page.annotations.set_tool(Tool::Rectangle);
    assert!(page.annotations.begin(Pointer::Mouse, point, page.size));
    page.annotations.finish(
        Pointer::Mouse,
        PagePoint::new(150.0, 150.0),
        false,
    );
    assert!(page.annotations.take_storage_rejection());
    assert!(page.annotations.is_empty());
    assert!(page.annotations.can_redo());
    assert!(page.annotations.redo());
    assert_eq!(page.annotations.texts().next().unwrap().text, "Safe");
}

#[test]
fn paste_over_archive_budget_keeps_editor_and_draft_in_sync() {
    let mut state = FastFill::default();
    let _ = update(&mut state, Message::SetTool(Tool::Text));
    let page_bytes = serde_json::to_vec(&state.pages.current().metadata)
        .unwrap()
        .len() as u64;
    let bytes = MAXIMUM_ARCHIVE_CONTENT_BYTES
        - state.pages.header_bytes
        - page_bytes
        - 1_000;
    state.pages.current_mut().asset_bytes.take();
    state.pages.current_mut().asset_bytes.set(bytes).unwrap();
    let _ = update(
        &mut state,
        Message::DrawPressed(Pointer::Mouse, PagePoint::new(100.0, 100.0), 1.0),
    );
    paste_text(&mut state, "Safe");
    paste_text(&mut state, &"x".repeat(2_000));
    assert_eq!(state.text_content.text(), "Safe");
    assert_eq!(state.annotations().text_preview().unwrap().text, "Safe");
    assert!(state.status_is_error);
    let _ = update(&mut state, Message::ViewportResized);
    assert!(!state.annotations().has_text_edit());
    assert_eq!(state.annotations().texts().next().unwrap().text, "Safe");
}

fn annotated_image_page() -> FastFill {
    let mut state = annotated_page();
    state.pages.current_mut().source = PageSource::Image(test_image("one"));
    state
}

#[test]
fn page_limit_and_canceled_adds_keep_the_current_document() {
    let mut state = FastFill::default();
    let _ = update(&mut state, Message::AddPage);
    let _ =
        update(&mut state, Message::ImagePicked(PickPurpose::Add, Ok(None)));
    assert_eq!(state.pages.len(), 1);
    assert!(state.image().is_none());
    for index in 0..MAXIMUM_RASTER_PAGES {
        let _ = update(&mut state, Message::AddPage);
        let _ = update(
            &mut state,
            Message::ImagePicked(
                PickPurpose::Add,
                Ok(Some(test_image(&index.to_string()))),
            ),
        );
    }
    assert_eq!(state.pages.len(), 20);
    let _ = update(&mut state, Message::AddPage);
    assert_eq!(state.image_picker, ImagePicker::Idle);
    assert!(state.status_is_error);
    assert_eq!(state.pages.len(), 20);
    assert_eq!(state.image().unwrap().name, "19.png");
}

#[test]
fn project_pixel_limit_rejects_add_and_pdf_batch_without_changes() {
    let mut pages = Pages::default();
    let mut large = test_image("large");
    large.info.width = 10_000;
    large.info.height = 5_000;
    assert!(!pages.import_images(&vec![large.clone(); 5]));
    assert_eq!(pages.len(), 1);
    assert!(matches!(pages.current().source, PageSource::Blank));

    for _ in 0..4 {
        assert!(pages.add_image(large.clone()));
    }
    assert_eq!(pages.len(), 4);
    assert!(!pages.add_image(large.clone()));
    assert_eq!(pages.len(), 4);
    assert!(pages.replace_image(large));
    assert_eq!(pages.len(), 4);
}

#[test]
fn page_switch_accepts_pending_text_and_cancels_a_shape_draft() {
    let mut state = annotated_image_page();
    let _ = update(&mut state, Message::AddPage);
    let _ = update(
        &mut state,
        Message::ImagePicked(PickPurpose::Add, Ok(Some(test_image("two")))),
    );
    let _ = update(&mut state, Message::SetTool(Tool::Text));
    let _ = update(
        &mut state,
        Message::DrawPressed(Pointer::Mouse, PagePoint::new(100.0, 100.0), 1.0),
    );
    paste_text(&mut state, "Keep on page two");
    let _ = update(&mut state, Message::SelectPage(0));
    let _ = update(&mut state, Message::SelectPage(1));
    assert_eq!(
        state.annotations().texts().next().unwrap().text,
        "Keep on page two"
    );
    assert!(!state.annotations().has_text_edit());

    let _ = update(&mut state, Message::SetTool(Tool::Rectangle));
    let _ = update(
        &mut state,
        Message::DrawPressed(Pointer::Mouse, PagePoint::new(300.0, 300.0), 1.0),
    );
    let _ = update(&mut state, Message::SelectPage(0));
    let _ = update(&mut state, Message::SelectPage(1));
    assert!(state.annotations().active_pointer().is_none());
    assert_eq!(
        state.annotations().shapes().cloned().collect::<Vec<_>>(),
        []
    );
}

#[test]
fn invalid_or_modal_page_messages_cannot_change_the_document() {
    let mut state = annotated_page();
    let _ = update(&mut state, Message::SelectPage(usize::MAX));
    let _ = update(&mut state, Message::MovePageLeft);
    let _ = update(&mut state, Message::MovePageRight);
    assert_eq!(state.pages.active_index(), 0);
    assert_eq!(
        state
            .annotations()
            .shapes()
            .cloned()
            .collect::<Vec<_>>()
            .len(),
        1
    );

    let _ = update(&mut state, Message::AskDeletePage);
    for message in [Message::Undo, Message::AddPage, Message::SelectPage(1)] {
        let _ = update(&mut state, message);
    }
    assert_eq!(state.pages.len(), 1);
    assert_eq!(
        state
            .annotations()
            .shapes()
            .cloned()
            .collect::<Vec<_>>()
            .len(),
        1
    );
    let _ = update(&mut state, Message::CancelInteraction);
    assert!(!state.confirm_delete_page);

    // A late picker response must not replace the current page.
    let _ = update(
        &mut state,
        Message::ImagePicked(
            PickPurpose::Replace,
            Ok(Some(test_image("late"))),
        ),
    );
    assert!(state.image().is_none());
    assert_eq!(
        state
            .annotations()
            .shapes()
            .cloned()
            .collect::<Vec<_>>()
            .len(),
        1
    );
}

#[test]
fn tool_defaults_follow_page_switches_without_mutating_old_objects() {
    let mut state = annotated_image_page();
    let original = state.annotations().shapes().next().unwrap().clone();
    let _ = update(&mut state, Message::SetTool(Tool::Line));
    let _ = update(
        &mut state,
        Message::SetColor(crate::app::AnnotationColor::Red),
    );
    let _ = update(
        &mut state,
        Message::StrokeWidth(crate::app::stroke_controls::Event::Input(
            "6".into(),
        )),
    );
    let _ = update(
        &mut state,
        Message::StrokeWidth(crate::app::stroke_controls::Event::Apply),
    );
    let _ = update(&mut state, Message::AddPage);
    let _ = update(
        &mut state,
        Message::ImagePicked(PickPurpose::Add, Ok(Some(test_image("two")))),
    );
    let style = state.annotations().current_style().unwrap();
    assert_eq!(style.color, crate::app::AnnotationColor::Red);
    assert_eq!(style.stroke_width, 6.0);

    let _ = update(
        &mut state,
        Message::SetColor(crate::app::AnnotationColor::Blue),
    );
    let _ = update(&mut state, Message::SelectPage(0));
    let style = state.annotations().current_style().unwrap();
    assert_eq!(style.color, crate::app::AnnotationColor::Blue);
    assert_eq!(
        state.annotations().shapes().cloned().collect::<Vec<_>>(),
        [original]
    );
}
