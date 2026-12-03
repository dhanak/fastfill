use super::{FastFill, ImagePicker, Message, TEXT_EDITOR_ID, page_size};
use crate::appearance::{
    self, CONTROL_HEIGHT, action_button, annotation_color, text_font,
};
use crate::icons::Glyph;
use crate::page_canvas::{CanvasLayer, PageCanvas, page_viewport};
use fastfill::annotations::{
    AnnotationColor, TEXT_EDITOR_HORIZONTAL_PADDING,
    TEXT_EDITOR_VERTICAL_PADDING, TEXT_LINE_HEIGHT,
};
use fastfill::geometry::Point as PagePoint;
use fastfill::geometry::Rect as PageRect;
use iced::widget::{
    Column, Space, canvas, column, container, progress_bar, responsive, row,
    text, text_editor, tooltip,
};
use iced::{Background, Border, Color, Element, Fill, Padding, Size, keyboard};

pub(super) fn canvas_viewport(window: Size) -> PageRect {
    if super::phone::active(window) {
        return page_viewport(super::phone::canvas_size(window));
    }
    let workspace_width = (window.width - super::rail::WIDTH).max(1.0);
    let workspace_height = (window.height - appearance::HEADER_HEIGHT).max(1.0);
    let wide = workspace_width >= appearance::PANEL_MIN_WORKSPACE_WIDTH;
    let canvas = Size::new(
        workspace_width
            - if wide {
                appearance::TOOLS_PANEL_WIDTH
            } else {
                0.0
            },
        workspace_height
            - if wide {
                0.0
            } else {
                appearance::TOOLBAR_HEIGHT
            },
    );
    page_viewport(canvas)
}

fn heading(
    state: &FastFill,
    viewport: PageRect,
    width: f32,
) -> Element<'_, Message> {
    let compact = width < 1_020.0;
    let tiny = width < 560.0;
    let project_width = if width < 440.0 {
        96.0
    } else if width < 650.0 {
        126.0
    } else if compact {
        190.0
    } else {
        240.0
    };
    let enabled = super::project_view::enabled(state);
    let zoom = |factor| Message::ZoomAt {
        factor,
        anchor: viewport.center(),
        viewport,
    };
    let title = super::project_view::menu(state, project_width, CONTROL_HEIGHT);
    let mut bar = row![title];
    if !tiny {
        bar = bar
            .push(super::toolbar::icon_button(
                Glyph::Undo,
                "Undo",
                false,
                (enabled && state.annotations().can_undo())
                    .then_some(Message::Undo),
            ))
            .push(super::toolbar::icon_button(
                Glyph::Redo,
                "Redo",
                false,
                (enabled && state.annotations().can_redo())
                    .then_some(Message::Redo),
            ));
    }
    bar = bar.push(status_slot(state, width));
    bar = bar
        .push(super::toolbar::icon_button(
            Glyph::ZoomOut,
            "Zoom out",
            false,
            enabled.then_some(zoom(0.8)),
        ))
        .push(super::toolbar::icon_button(
            Glyph::ZoomIn,
            "Zoom in",
            false,
            enabled.then_some(zoom(1.25)),
        ));
    if !compact {
        bar = bar
            .push(super::project_view::view_action(
                Glyph::ActualSize,
                "1:1",
                enabled.then_some(Message::OneToOne(viewport)),
            ))
            .push(super::project_view::view_action(
                Glyph::Fit,
                "Fit",
                enabled.then_some(Message::Fit),
            ));
    }
    bar = bar.push(super::project_view::save(state, tiny, CONTROL_HEIGHT));
    if compact {
        bar = bar.push(super::toolbar::icon_button(
            Glyph::More,
            "More commands",
            state.open_menu == Some(super::menu::Kind::More),
            enabled.then_some(Message::ToggleMenu(super::menu::Kind::More)),
        ));
    } else {
        bar = bar
            .push(super::project_view::export(state))
            .push(super::toolbar::icon_button(
                Glyph::Search,
                format!("Commands ({}+.)", super::command::label()),
                false,
                super::palette::can_open(state)
                    .then_some(Message::Palette(super::palette::Event::Toggle)),
            ))
            .push(super::toolbar::icon_button(
                Glyph::Help,
                "Shortcuts",
                false,
                super::help::can_open(state).then_some(Message::ShowShortcuts),
            ));
    }
    container(bar.spacing(8).align_y(iced::Alignment::Center))
        .padding([8, 12])
        .height(appearance::HEADER_HEIGHT)
        .width(Fill)
        .style(container::bordered_box)
        .into()
}

fn status_slot(state: &FastFill, width: f32) -> Element<'static, Message> {
    if width < 400.0
        || matches!(
            state.project.operation,
            super::project::Operation::ExportingPdf { .. }
        )
    {
        return Space::new().width(Fill).into();
    }
    let status = if state.status.is_empty() || state.status_is_error {
        if state.pages.current().has_source() {
            "Ready".to_owned()
        } else {
            "Add an image, import a PDF, or draw on the blank page.".to_owned()
        }
    } else {
        state.status.clone()
    };
    let status_text: Element<'static, Message> =
        container(text(status.clone()).size(13))
            .width(Fill)
            .clip(true)
            .into();
    tooltip(
        status_text,
        container(text(status).size(13))
            .padding([6, 10])
            .style(container::rounded_box),
        tooltip::Position::Bottom,
    )
    .delay(std::time::Duration::from_millis(500))
    .into()
}

fn notifications(state: &FastFill) -> Option<Element<'_, Message>> {
    let mut notices: Vec<Element<'_, Message>> = Vec::new();
    if let Some(notice) = &state.notice {
        notices.push(
            container(
                row![
                    text(format!("⚠ {}", notice.message)).size(14).width(Fill),
                    action_button("Dismiss", Some(Message::DismissNotice)),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            )
            .style(if notice.error {
                container::danger
            } else {
                container::warning
            })
            .padding([6, 10])
            .into(),
        );
    }
    if let Some(warning) = super::page_edit::warning(state) {
        notices.push(warning);
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(banner) = super::recovery::banner(state) {
        notices.push(banner);
    }
    let pdf_progress = match &state.project.operation {
        super::project::Operation::ImportingPdf {
            progress, cancel, ..
        } => Some((
            *progress,
            None,
            "Cancel PDF import",
            (!cancel.load(std::sync::atomic::Ordering::Relaxed))
                .then_some(Message::CancelPdfImport),
        )),
        super::project::Operation::ExportingPdf {
            progress, cancel, ..
        } => Some((
            *progress,
            (!state.status_is_error && !state.status.is_empty())
                .then_some(state.status.as_str()),
            "Cancel PDF export",
            (!cancel.load(std::sync::atomic::Ordering::Relaxed))
                .then_some(Message::CancelPdfExport),
        )),
        _ => None,
    };
    if let Some((progress, status, label, message)) = pdf_progress {
        let meter = Column::with_children(
            status.map(|status| text(status).size(13).into()),
        )
        .push(progress_bar(0.0..=1.0, progress).girth(8).length(Fill))
        .spacing(4)
        .width(Fill);
        notices.push(
            container(
                row![meter, action_button(label, message)]
                    .spacing(12)
                    .align_y(iced::Alignment::Center),
            )
            .padding(8)
            .style(container::bordered_box)
            .into(),
        );
    }
    if notices.is_empty() {
        return None;
    }
    Some(
        container(
            container(Column::with_children(notices).spacing(4))
                .width(Fill)
                .max_width(900),
        )
        .width(Fill)
        .height(Fill)
        .align_x(iced::Alignment::Center)
        .padding(Padding {
            top: appearance::HEADER_HEIGHT + 8.0,
            left: 16.0,
            right: 16.0,
            ..Padding::ZERO
        })
        .into(),
    )
}

pub(super) fn view(state: &FastFill) -> Element<'_, Message> {
    #[cfg(all(feature = "native-camera", not(target_arch = "wasm32")))]
    if state.camera.is_open() {
        return super::camera::view(state);
    }
    if state.page_editor.is_open() {
        return super::page_edit::view(state);
    }
    let layout = responsive(move |available| {
        if super::phone::active(available) {
            return super::phone::view(state, available);
        }
        let viewport = canvas_viewport(available);
        column![
            heading(state, viewport, available.width),
            row![
                super::rail::view(state),
                responsive(move |available| {
                    super::toolbar::workspace(state, available)
                }),
            ]
            .width(Fill)
            .height(Fill),
        ]
        .width(Fill)
        .height(Fill)
        .into()
    });

    // Separate renderer layers keep page images below the modal and its scrim.
    iced::widget::stack![
        iced::widget::Space::new().width(Fill).height(Fill),
        layout,
    ]
    .extend(notifications(state))
    .extend(super::rail::overlay(state))
    .extend(super::menu::overlay(state))
    .extend(super::palette::view(state))
    .extend(super::confirmation::view(state))
    .extend(super::project_view::rename(state))
    .extend(super::help::view(state))
    .width(Fill)
    .height(Fill)
    .clip(true)
    .into()
}

pub(super) fn document(state: &FastFill) -> Element<'_, Message> {
    responsive(move |available| {
        let page_size = page_size(state);
        let active = state.pages.current();
        let waiting = super::pdf_preview::waiting(state);
        let page = PageCanvas {
            image: state.image(),
            navigation: state.navigation,
            page_size,
            annotations: state.annotations(),
            input_epoch: state.input_epoch,
            input_enabled: state.image_picker == ImagePicker::Idle
                && state.project.is_idle()
                && state.project.name_draft.is_none()
                && !state.confirm_delete_all
                && !state.confirm_delete_page
                && !state.show_shortcuts
                && !state.palette.open
                && state.open_menu.is_none()
                && !state.phone.is_open()
                && !waiting
                && state.dragged_page.is_none(),
            modifiers: state.modifiers,
            layer: CanvasLayer::Overlay,
        };
        // iced batches unlike primitives within one canvas. Stack each layer.
        let background = PageCanvas {
            layer: CanvasLayer::Background,
            input_enabled: false,
            ..page
        };
        // iced leaves a stack's first child unlayered. An empty base makes
        // even the page background respect the canvas viewport's clip.
        let mut layers = iced::widget::stack![
            iced::widget::Space::new().width(Fill).height(Fill),
            canvas(background).width(Fill).height(Fill),
        ];
        for annotation in state.annotations().ordered_annotations() {
            let annotation = PageCanvas {
                layer: CanvasLayer::Annotation(annotation),
                input_enabled: false,
                ..page
            };
            layers = layers.push(canvas(annotation).width(Fill).height(Fill));
        }
        layers = layers.push(canvas(page).width(Fill).height(Fill));
        if waiting {
            let label = active.pdf_preview_error.as_ref().map_or_else(
                || "Rendering PDF page…".into(),
                |error| format!("Could not preview PDF page: {error}"),
            );
            let label = container(text(label).size(15))
                .padding(12)
                .style(container::rounded_box);
            layers = layers.push(container(label).center(Fill));
        }
        if let Some((_, bounds, format, _)) = state.annotations().text_edit()
            && let Some(view) =
                state.navigation.view(page_size, page_viewport(available))
        {
            let page = view.page_rect();
            let scale = page.width / page_size.width;
            let position =
                view.page_to_view(PagePoint::new(bounds.x, bounds.y));
            let width =
                bounds.width * scale + 2.0 * TEXT_EDITOR_HORIZONTAL_PADDING;
            let height =
                bounds.height * scale + 2.0 * TEXT_EDITOR_VERTICAL_PADDING;
            let left = position.x - TEXT_EDITOR_HORIZONTAL_PADDING;
            let top = position.y - TEXT_EDITOR_VERTICAL_PADDING;
            let editor = text_editor(&state.text_content)
                .placeholder("Text")
                .padding([
                    TEXT_EDITOR_VERTICAL_PADDING,
                    TEXT_EDITOR_HORIZONTAL_PADDING,
                ])
                .font(text_font(format))
                .size(format.font_size * scale)
                .line_height(TEXT_LINE_HEIGHT)
                .wrapping(iced::advanced::text::Wrapping::None)
                .width(width)
                .height(height)
                .style(move |theme, status| {
                    inline_text_style(theme, status, format.color)
                });
            let editor = if state.canvas_text_editable() {
                editor
                    .id(TEXT_EDITOR_ID)
                    .on_action(Message::TextAction)
                    .key_binding(text_key_binding)
            } else {
                editor
            };
            layers = layers.push(
                container(editor).width(Fill).height(Fill).padding(Padding {
                    top,
                    left,
                    ..Padding::ZERO
                }),
            );
        }
        layers.width(Fill).height(Fill).clip(true).into()
    })
    .into()
}

fn inline_text_style(
    theme: &iced::Theme,
    status: text_editor::Status,
    color: AnnotationColor,
) -> text_editor::Style {
    let style = text_editor::default(theme, status);
    text_editor::Style {
        background: Background::Color(Color::from_rgba8(255, 255, 255, 0.72)),
        border: Border {
            width: 2.0,
            color: Color::from_rgb8(0, 102, 204),
            ..style.border
        },
        placeholder: Color::from_rgb8(72, 72, 72),
        value: annotation_color(color),
        ..style
    }
}

fn text_key_binding(
    key: text_editor::KeyPress,
) -> Option<text_editor::Binding<Message>> {
    if matches!(key.status, text_editor::Status::Focused { .. })
        && let Some(message) =
            super::controller::text_format_shortcut(&key.key, key.modifiers)
    {
        return Some(text_editor::Binding::Custom(Message::KeyboardShortcut(
            Box::new(message),
        )));
    }
    if accepts_text(&key.key, key.modifiers) {
        return Some(text_editor::Binding::Custom(Message::AcceptText));
    }
    #[cfg(target_arch = "wasm32")]
    {
        use super::web_clipboard::{Event, Kind};
        let command = super::command::pressed(key.modifiers);
        let binding = browser_key_binding(key, command)?;
        let kind = match binding {
            text_editor::Binding::Copy => Kind::Copy,
            text_editor::Binding::Cut => Kind::Cut,
            text_editor::Binding::Paste => Kind::Paste,
            other => return Some(other),
        };
        Some(text_editor::Binding::Custom(Message::BrowserClipboard(
            Event::Request(kind),
        )))
    }
    #[cfg(not(target_arch = "wasm32"))]
    text_editor::Binding::from_key_press(key)
}

#[cfg(any(target_arch = "wasm32", test))]
fn browser_key_binding<Message>(
    mut key: text_editor::KeyPress,
    command: bool,
) -> Option<text_editor::Binding<Message>> {
    use text_editor::Binding;
    if matches!(key.status, text_editor::Status::Focused { .. })
        && command
        && !key.modifiers.alt()
    {
        match key.key.to_latin(key.physical_key) {
            Some('a') => return Some(Binding::SelectAll),
            Some('c') => return Some(Binding::Copy),
            Some('x') => return Some(Binding::Cut),
            Some('v') => return Some(Binding::Paste),
            Some(_) => return None, // Application commands cannot insert text.
            None => key.text = None,
        }
    } else if key.modifiers.control() && key.modifiers.alt() {
        // AltGr is text input, including AltGr+C on some layouts.
        key.modifiers.remove(keyboard::Modifiers::CTRL);
    }
    Binding::from_key_press(key)
}

fn accepts_text(key: &keyboard::Key, modifiers: keyboard::Modifiers) -> bool {
    matches!(
        key.as_ref(),
        keyboard::Key::Named(keyboard::key::Named::Enter)
    ) && !modifiers.shift()
}

#[cfg(test)]
mod tests {
    use super::{accepts_text, browser_key_binding, text_key_binding};
    use crate::app::{Message, controller};
    use iced::keyboard;
    use iced::widget::text_editor::{Binding, KeyPress, Status};

    #[test]
    fn export_banner_shows_each_source_at_phone_width() {
        use crate::app::{FastFill, project::Operation};
        use fastfill::pdf_import::PdfStage;
        use iced::advanced::renderer::Headless;
        use iced::advanced::{Layout, layout, widget};
        use iced::{Rectangle, Renderer, Size};

        #[derive(Default)]
        struct Labels(Vec<(String, Rectangle)>);

        impl widget::Operation for Labels {
            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn widget::Operation),
            ) {
                operate(self);
            }

            fn text(
                &mut self,
                _: Option<&widget::Id>,
                bounds: Rectangle,
                text: &str,
            ) {
                self.0.push((text.into(), bounds));
            }
        }

        let mut state = FastFill::default();
        let _ = controller::update(&mut state, Message::ExportPdf);
        let Operation::ExportingPdf { id, .. } = state.project.operation else {
            panic!("expected an active PDF export");
        };
        let renderer =
            iced::futures::executor::block_on(<Renderer as Headless>::new(
                iced::Font::with_name("Fira Sans"),
                iced::Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap();
        let phone = Size::new(320.0, 568.0);
        for done in 0..2 {
            let _ = controller::update(
                &mut state,
                Message::PdfExportProgress(id, done, 2, PdfStage::Interpreting),
            );
            let mut banner = super::notifications(&state).unwrap();
            let mut tree = widget::Tree::new(banner.as_widget());
            let node = banner.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(phone, phone),
            );
            let mut labels = Labels::default();
            banner.as_widget_mut().operate(
                &mut tree,
                Layout::new(&node),
                &renderer,
                &mut labels,
            );
            let label_bounds = |label: &str| {
                labels.0.iter().find(|(text, _)| text == label).unwrap().1
            };
            let status = label_bounds(&format!(
                "Copying original PDF {} of 2…",
                done + 1
            ));
            let cancel = label_bounds("Cancel PDF export");
            assert!(status.x + status.width <= cancel.x);
            assert!(cancel.x + cancel.width <= phone.width);
        }
    }

    #[test]
    fn formatting_keys_are_captured_once_without_inserting_letters() {
        use keyboard::{Key, Modifiers, key};
        for (letter, expected) in [
            ("b", Message::ToggleTextBold),
            ("I", Message::ToggleTextItalic),
            ("u", Message::ToggleTextUnderline),
        ] {
            let event = KeyPress {
                key: Key::Character(letter.into()),
                modified_key: Key::Character(letter.into()),
                physical_key: key::Physical::Code(key::Code::KeyB),
                modifiers: Modifiers::COMMAND,
                text: Some(letter.into()),
                status: Status::Focused { is_hovered: false },
            };
            let Some(Binding::Custom(Message::KeyboardShortcut(message))) =
                text_key_binding(event.clone())
            else {
                panic!("formatting must consume the key without typing");
            };
            assert_eq!(
                std::mem::discriminant(message.as_ref()),
                std::mem::discriminant(&expected)
            );
            assert!(
                controller::shortcut_message(
                    event.key.clone(),
                    event.modifiers,
                    iced::event::Status::Captured
                )
                .is_none()
            );
            let mut plain = event.clone();
            plain.modifiers = Modifiers::empty();
            assert!(matches!(
                text_key_binding(plain),
                Some(Binding::Insert(_))
            ));
            let mut altgr = event.clone();
            altgr.modifiers |= Modifiers::ALT;
            assert!(!matches!(
                text_key_binding(altgr),
                Some(Binding::Custom(_))
            ));
            let inactive = KeyPress {
                status: Status::Active,
                ..event
            };
            assert!(text_key_binding(inactive).is_none());
        }
    }

    #[test]
    fn browser_command_letters_do_not_type_but_clipboard_and_altgr_work() {
        use keyboard::{Key, Modifiers, key};
        let event = |letter: &str, modifiers| KeyPress {
            key: Key::Character(letter.into()),
            modified_key: Key::Character(letter.into()),
            physical_key: key::Physical::Code(key::Code::KeyC),
            modifiers,
            text: Some(letter.into()),
            status: Status::Focused { is_hovered: false },
        };
        for modifiers in [Modifiers::CTRL, Modifiers::LOGO] {
            for letter in ["s", "o", "n", "z", "S"] {
                assert!(
                    browser_key_binding::<()>(event(letter, modifiers), true)
                        .is_none()
                );
            }
            for (letter, expected) in [
                ("a", Binding::SelectAll),
                ("c", Binding::Copy),
                ("x", Binding::Cut),
                ("v", Binding::Paste),
            ] {
                assert_eq!(
                    browser_key_binding::<()>(event(letter, modifiers), true),
                    Some(expected)
                );
            }
        }
        let mut altgr = event("c", Modifiers::CTRL | Modifiers::ALT);
        altgr.text = Some("ć".into());
        assert_eq!(
            browser_key_binding::<()>(altgr, true),
            Some(Binding::Insert('ć'))
        );
    }

    #[test]
    fn plain_enter_accepts_but_shift_enter_does_not() {
        let enter = keyboard::Key::Named(keyboard::key::Named::Enter);

        assert!(accepts_text(&enter, keyboard::Modifiers::empty()));
        assert!(!accepts_text(&enter, keyboard::Modifiers::SHIFT));
    }
}
