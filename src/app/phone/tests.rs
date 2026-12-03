use super::*;
use crate::app::controller::update;
use crate::app::tests::click_element;
use fastfill::annotations::Pointer;
use fastfill::geometry::Point as PagePoint;
use iced::advanced::renderer::Headless;
use iced::advanced::{Layout, layout, widget};
use iced::widget::image::Handle;
use iced::{Event as Input, Point, Renderer, mouse, touch};
use std::sync::Arc;

fn renderer() -> Renderer {
    crate::appearance::initialize_fonts();
    iced::futures::executor::block_on(<Renderer as Headless>::new(
        iced::Font::with_name("Fira Sans"),
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("software renderer")
}

fn layout(
    view: &mut Element<'_, Message>,
    renderer: &Renderer,
    size: Size,
) -> (widget::Tree, layout::Node) {
    let mut tree = widget::Tree::new(view.as_widget());
    let node = view.as_widget_mut().layout(
        &mut tree,
        renderer,
        &layout::Limits::new(size, size),
    );
    (tree, node)
}

#[test]
fn project_menu_waits_for_the_drawing_finger_to_release() {
    let mut state = FastFill::default();
    let _ = update(&mut state, Message::SetTool(Tool::Rectangle));
    let pointer = Pointer::Touch(2);
    let start = PagePoint::new(100.0, 100.0);
    let _ = update(&mut state, Message::DrawPressed(pointer, start, 1.0));
    assert_eq!(state.annotations().active_pointer(), Some(pointer));

    let renderer = renderer();
    let window = Size::new(390.0, 844.0);
    let tap_project = |state: &FastFill| {
        let mut phone = view(state, window);
        let (mut tree, node) = layout(&mut phone, &renderer, window);
        click_element(
            &mut phone,
            &mut tree,
            &node,
            &renderer,
            Point::new(70.0, 28.0),
            true,
        )
    };
    assert!(tap_project(&state).is_empty());
    let _ = update(&mut state, Message::ToggleMenu(menu::Kind::Project));
    assert!(state.open_menu.is_none());

    let mut messages = Vec::new();
    {
        let mut phone = view(&state, window);
        let (mut tree, node) = layout(&mut phone, &renderer, window);
        phone.as_widget_mut().update(
            &mut tree,
            &Input::Touch(touch::Event::FingerLifted {
                id: touch::Finger(2),
                position: Point::new(140.0, 250.0),
            }),
            Layout::new(&node),
            mouse::Cursor::Unavailable,
            &renderer,
            &mut iced::advanced::clipboard::Null,
            &mut iced::advanced::Shell::new(&mut messages),
            &node.bounds(),
        );
    }
    for message in messages {
        let _ = update(&mut state, message);
    }
    assert!(state.annotations().active_pointer().is_none());
    assert_eq!(state.annotations().shapes().count(), 1);
    for message in tap_project(&state) {
        let _ = update(&mut state, message);
    }
    assert_eq!(state.open_menu, Some(menu::Kind::Project));
}

#[test]
fn phone_canvas_and_controls_fit_portrait_and_landscape() {
    let state = FastFill::default();
    let renderer = renderer();
    for window in [
        Size::new(320.0, 568.0),
        Size::new(390.0, 844.0),
        Size::new(844.0, 390.0),
    ] {
        assert!(fits(window));
        let mut phone = view(&state, window);
        let (mut tree, node) = layout(&mut phone, &renderer, window);
        let [header, canvas, dock] = node.children()[0].children() else {
            panic!("expected header, canvas, and dock");
        };
        assert_eq!(canvas.size(), canvas_size(window));
        assert_eq!(header.size(), Size::new(window.width, HEADER_HEIGHT));
        assert_eq!(dock.size(), Size::new(window.width, DOCK_HEIGHT));
        let controls = dock.children()[0].children();
        assert_eq!(controls.len(), 6);
        assert!(controls.iter().all(|node| {
            node.size().width >= CONTROL && node.size().height >= CONTROL
        }));
        let messages = click_element(
            &mut phone,
            &mut tree,
            &node,
            &renderer,
            Point::new(window.width - 146.0, 28.0),
            true,
        );
        assert!(matches!(
            messages.as_slice(),
            [Message::Phone(Event::Show(Sheet::Pages { .. }))]
        ));
        let messages = click_element(
            &mut phone,
            &mut tree,
            &node,
            &renderer,
            Point::new(window.width * 0.75, window.height - 28.0),
            true,
        );
        assert!(matches!(
            messages.as_slice(),
            [Message::Phone(Event::Show(Sheet::Tools))]
        ));
    }
    assert!(!fits(Size::new(1280.0, 800.0)));
    assert!(!fits(Size::new(800.0, 650.0)));
}

#[test]
fn swipe_over_thumbnail_scrolls_then_tap_selects_a_new_page() {
    use crate::app::pdf::PreparedPage;

    let mut state = FastFill::default();
    let pages: Vec<_> = (0..27)
        .map(|_| PreparedPage {
            dimensions: (600, 900),
            thumbnail: Handle::from_rgba(1, 1, vec![255; 4]),
        })
        .collect();
    assert!(state.pages.import_pdf(&pages, &Arc::new(Vec::new())));
    let size = Size::new(320.0, 568.0);
    let _ = update(&mut state, show(pages_sheet(size)));
    let renderer = renderer();
    let mut element = view(&state, size);
    let (mut tree, node) = layout(&mut element, &renderer, size);
    let id = touch::Finger(1);
    let start = Point::new(80.0, 425.0);
    let end = Point::new(start.x, start.y - TILE_HEIGHT - GRID_GAP);
    let mut messages = Vec::new();
    for event in [
        touch::Event::FingerPressed {
            id,
            position: start,
        },
        touch::Event::FingerMoved { id, position: end },
        touch::Event::FingerLifted { id, position: end },
    ] {
        element.as_widget_mut().update(
            &mut tree,
            &Input::Touch(event),
            Layout::new(&node),
            mouse::Cursor::Unavailable,
            &renderer,
            &mut iced::advanced::clipboard::Null,
            &mut iced::advanced::Shell::new(&mut messages),
            &node.bounds(),
        );
    }
    assert!(messages.is_empty(), "swiping a tile issued {messages:?}");
    let messages =
        click_element(&mut element, &mut tree, &node, &renderer, end, true);
    assert!(
        matches!(messages.as_slice(), [Message::Phone(Event::Choose(command))]
        if matches!(command.as_ref(), Message::SelectPage(2)))
    );
    drop(element);
    for message in messages {
        let _ = update(&mut state, message);
    }
    assert_eq!(state.pages.active_index(), 2);
    assert!(!state.phone.is_open());

    let id = state.pages.current().metadata.id;
    let _ = update(&mut state, show(Sheet::Manage));
    let _ = update(&mut state, choose(Message::MovePageRight));
    assert_eq!(state.pages.active_index(), 3);
    assert_eq!(state.pages.current().metadata.id, id);
}

#[test]
fn sheets_block_background_delete_and_keep_the_style_delete_action() {
    use crate::app::tests::annotated_page;
    use iced::keyboard::{self, Key, Location, Modifiers, key};

    let mut state = annotated_page();
    assert!(state.annotations().has_selection());
    let delete = crate::app::normal_event(
        Input::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(key::Named::Delete),
            modified_key: Key::Named(key::Named::Delete),
            physical_key: key::Physical::Code(key::Code::Delete),
            location: Location::Standard,
            modifiers: Modifiers::empty(),
            text: None,
            repeat: false,
        }),
        iced::event::Status::Ignored,
        iced::window::Id::unique(),
    )
    .unwrap();
    for sheet in [Sheet::Pages { columns: 2 }, Sheet::Style] {
        let _ = update(&mut state, show(sheet));
        let _ = update(&mut state, delete.clone());
        assert_eq!(state.phone.sheet, Some(sheet));
        assert!(state.annotations().has_selection());
    }
    let _ = update(&mut state, Message::DeleteSelected);
    assert!(state.annotations().is_empty());
    assert_eq!(state.phone.sheet, Some(Sheet::Style));
}

#[test]
fn style_font_size_step_leaves_canvas_text_unfocused_until_close() {
    use crate::app::text_controls;
    use iced::futures::{StreamExt, executor::block_on};
    use iced::keyboard::{self, Key, Location, Modifiers, key};

    let mut state = FastFill::default();
    let _ = update(&mut state, Message::SetTool(Tool::Text));
    let _ = update(
        &mut state,
        Message::DrawPressed(Pointer::Mouse, PagePoint::new(90.0, 70.0), 1.0),
    );
    crate::app::tests::paste_text(&mut state, "Before");
    let _ = update(&mut state, show(Sheet::Style));
    let step = Message::FontSize(text_controls::Event::Step(1));
    let focus = update(&mut state, step);

    let renderer = renderer();
    let window = Size::new(390.0, 844.0);
    let type_after = |state: &FastFill, task: Task<Message>| {
        let mut phone = view(state, window);
        let (mut tree, node) = layout(&mut phone, &renderer, window);
        if let Some(mut actions) = iced_runtime::task::into_stream(task) {
            while let Some(action) = block_on(actions.next()) {
                if let iced_runtime::Action::Widget(mut operation) = action {
                    phone.as_widget_mut().operate(
                        &mut tree,
                        Layout::new(&node),
                        &renderer,
                        operation.as_mut(),
                    );
                }
            }
        }
        let mut messages = Vec::new();
        phone.as_widget_mut().update(
            &mut tree,
            &Input::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Character("x".into()),
                modified_key: Key::Character("x".into()),
                physical_key: key::Physical::Code(key::Code::KeyX),
                location: Location::Standard,
                modifiers: Modifiers::empty(),
                text: Some("x".into()),
                repeat: false,
            }),
            Layout::new(&node),
            mouse::Cursor::Unavailable,
            &renderer,
            &mut iced::advanced::clipboard::Null,
            &mut iced::advanced::Shell::new(&mut messages),
            &node.bounds(),
        );
        messages
    };
    assert!(type_after(&state, focus).is_empty());
    crate::app::tests::paste_text(&mut state, "Queued canvas edit");
    let _ = update(&mut state, Message::AcceptText);
    assert_eq!(state.annotations().text_preview().unwrap().text, "Before");

    let focus = update(&mut state, Message::Phone(Event::Close));
    let messages = type_after(&state, focus);
    assert!(matches!(messages.as_slice(), [Message::TextAction(_)]));
    for message in messages {
        let _ = update(&mut state, message);
    }
    assert_eq!(state.annotations().text_preview().unwrap().text, "Beforex");
}

#[test]
fn style_round_trip_keeps_browser_text_in_control_of_the_draft() {
    let mut state = FastFill::default();
    let _ = update(&mut state, Message::SetTool(Tool::Text));
    let _ = update(
        &mut state,
        Message::DrawPressed(Pointer::Mouse, PagePoint::new(90.0, 70.0), 1.0),
    );
    state.browser_text = Some(1);
    assert!(state.replace_browser_text("Before Style"));
    let _ = update(&mut state, show(Sheet::Style));
    let _ = update(&mut state, Message::Phone(Event::Close));
    assert!(!state.phone.is_open());

    crate::app::tests::paste_text(&mut state, "Canvas draft");
    let _ = update(&mut state, Message::AcceptText);
    assert_eq!(
        state.annotations().text_preview().unwrap().text,
        "Before Style"
    );
    assert!(state.replace_browser_text("Before Style and after"));
    state.browser_text = None;
    state.accept_text();
    assert_eq!(
        state.annotations().texts().next().unwrap().text,
        "Before Style and after"
    );
}

#[test]
fn style_escape_discards_numeric_drafts_and_close_applies_them() {
    use crate::app::{stroke_controls, text_controls};

    for (dismiss, apply) in [
        (Message::CancelInteraction, false),
        (Message::Phone(Event::Close), true),
    ] {
        let mut state = FastFill::default();
        let _ = update(&mut state, Message::SetTool(Tool::Text));
        let initial_size =
            state.annotations().current_text_format().unwrap().font_size;
        let _ = update(&mut state, show(Sheet::Style));
        let _ = update(
            &mut state,
            Message::FontSize(text_controls::Event::Input("48".into())),
        );
        assert!(state.font_size_input.is_some());
        let _ = update(&mut state, dismiss.clone());
        assert!(state.font_size_input.is_none());
        assert!(!state.phone.is_open());
        assert_eq!(
            state.annotations().current_text_format().unwrap().font_size,
            if apply { 48.0 } else { initial_size },
        );

        let _ = update(&mut state, Message::SetTool(Tool::Rectangle));
        let initial_width =
            state.annotations().current_style().unwrap().stroke_width;
        let _ = update(&mut state, show(Sheet::Style));
        let _ = update(
            &mut state,
            Message::StrokeWidth(stroke_controls::Event::Input("15".into())),
        );
        assert!(state.stroke_width_input.is_some());
        let _ = update(&mut state, dismiss);
        assert!(state.stroke_width_input.is_none());
        assert!(!state.phone.is_open());
        assert_eq!(
            state.annotations().current_style().unwrap().stroke_width,
            if apply { 15.0 } else { initial_width },
        );
    }
}

#[test]
fn style_undo_and_redo_discard_numeric_drafts_without_changing_history() {
    use crate::app::tests::annotated_page;
    use crate::app::{stroke_controls, text_controls};
    use fastfill::annotations::AnnotationColor;

    for (tool, draft) in [
        (
            Tool::Text,
            Message::FontSize(text_controls::Event::Input("48".into())),
        ),
        (
            Tool::Rectangle,
            Message::StrokeWidth(stroke_controls::Event::Input("15".into())),
        ),
    ] {
        let mut state = annotated_page();
        assert!(state.annotations_mut().set_color(AnnotationColor::Blue));
        let _ = update(&mut state, Message::Undo);
        assert!(state.annotations().can_undo());
        assert!(state.annotations().can_redo());
        let original = state.annotations().shapes().next().unwrap().clone();
        let _ = update(&mut state, Message::SetTool(tool));
        let format = state.annotations().current_text_format();
        let style = state.annotations().current_style();
        let _ = update(&mut state, show(Sheet::Style));
        for shortcut in [Message::Undo, Message::Redo] {
            let _ = update(&mut state, draft.clone());
            assert!(
                state.font_size_input.is_some()
                    || state.stroke_width_input.is_some()
            );
            let shortcut = Message::KeyboardShortcut(Box::new(shortcut));
            let _ = update(&mut state, shortcut.clone());
            assert!(state.font_size_input.is_none());
            assert!(state.stroke_width_input.is_none());
            assert_eq!(state.phone.sheet, Some(Sheet::Style));
            let _ = update(&mut state, shortcut);
            assert_eq!(state.annotations().shapes().next(), Some(&original));
        }
        let _ = update(&mut state, Message::Phone(Event::Close));
        assert_eq!(state.annotations().current_text_format(), format);
        assert_eq!(state.annotations().current_style(), style);
        assert_eq!(state.annotations().shapes().next(), Some(&original));
    }
}

#[test]
fn text_style_fits_a_short_portrait_sheet_and_scrolls_in_landscape() {
    let mut state = FastFill::default();
    let point = PagePoint::new(90.0, 70.0);
    let _ = update(&mut state, Message::SetTool(Tool::Text));
    let _ =
        update(&mut state, Message::DrawPressed(Pointer::Mouse, point, 1.0));
    state.edit_text(iced::widget::text_editor::Action::Edit(
        iced::widget::text_editor::Edit::Insert('A'),
    ));
    state.accept_text();
    assert!(state.annotations().has_selection());

    let renderer = renderer();
    for (window, scrolls) in [
        (Size::new(360.0, 560.0), false),
        (Size::new(640.0, 300.0), true),
    ] {
        let mut sheet = sheet_view(&state, window, Sheet::Style);
        let (_, node) = layout(&mut sheet, &renderer, window);
        let [_, panel] = node.children() else {
            panic!("expected scrim and panel");
        };
        let column = &panel.children()[0].children()[0];
        let scroll = &column.children()[1];
        let content = &scroll.children()[0];
        assert_eq!(content.size().height > scroll.size().height, scrolls);
    }
}

#[test]
fn sheets_preserve_text_and_a_dismiss_tap_does_not_draw() {
    let mut state = FastFill::default();
    let size = Size::new(390.0, 844.0);
    let _ = update(&mut state, show(Sheet::Tools));
    let _ = update(&mut state, choose(Message::SetTool(Tool::Arrow)));
    let _ = update(&mut state, Message::SetTool(Tool::Text));
    assert_eq!(state.phone.drawing_tool, Tool::Arrow);
    assert!(!state.phone.is_open());

    let page = state.pages.current().size;
    let point = PagePoint::new(90.0, 70.0);
    assert!(state.annotations_mut().begin_text(point, page, 1.0));
    let _ = update(&mut state, show(Sheet::Style));
    let _ = update(&mut state, Message::ToggleTextBold);
    assert!(resize(&mut state, Size::new(390.0, 540.0)).is_some());
    assert!(state.annotations().has_text_edit());

    let renderer = renderer();
    let mut element = view(&state, size);
    let (mut tree, node) = layout(&mut element, &renderer, size);
    let panel_margin = click_element(
        &mut element,
        &mut tree,
        &node,
        &renderer,
        Point::new(12.0, size.height - 12.0),
        true,
    );
    assert!(panel_margin.is_empty());
    let messages = click_element(
        &mut element,
        &mut tree,
        &node,
        &renderer,
        Point::new(80.0, 150.0),
        true,
    );
    assert!(matches!(
        messages.as_slice(),
        [Message::Phone(Event::Close)]
    ));
    drop(element);
    for message in messages {
        let _ = update(&mut state, message);
    }
    assert!(!state.phone.is_open());
    assert!(state.annotations().has_text_edit());
    assert!(state.annotations().current_text_format().unwrap().bold);

    let _ = update(&mut state, show(Sheet::Style));
    let _ =
        update(&mut state, Message::DrawPressed(Pointer::Mouse, point, 1.0));
    assert!(state.annotations().has_text_edit());
    assert!(resize(&mut state, Size::new(1100.0, 700.0)).is_none());
    assert!(!state.phone.is_open());
}
