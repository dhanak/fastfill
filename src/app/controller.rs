use super::text::measure_text;
use super::{FastFill, ImagePicker, Message, TEXT_EDITOR_ID, page_size};
use fastfill::annotations::{DragModifiers, Pointer, Tool};
use fastfill::geometry::Point as PagePoint;
use iced::widget::text_editor;
use iced::{Task, keyboard};

pub(super) fn shortcut_message(
    key: keyboard::Key,
    modifiers: keyboard::Modifiers,
    status: iced::event::Status,
) -> Option<Message> {
    let command = super::command::pressed(modifiers) && !modifiers.alt();
    if status == iced::event::Status::Ignored
        && let Some(message) = text_format_shortcut(&key, modifiers)
    {
        return Some(message);
    }
    // Focused text fields own Delete; Escape still cancels their numeric draft.
    if status == iced::event::Status::Captured
        && key == keyboard::Key::Named(keyboard::key::Named::Delete)
    {
        return None;
    }
    match key {
        keyboard::Key::Character(value)
            if (command || modifiers.control()) && value == "." =>
        {
            Some(Message::Palette(super::palette::Event::Toggle))
        }
        keyboard::Key::Named(keyboard::key::Named::F1) => {
            Some(Message::ShowShortcuts)
        }
        keyboard::Key::Character(value)
            if command && value.eq_ignore_ascii_case("a") =>
        {
            (status == iced::event::Status::Ignored)
                .then_some(Message::SelectAll)
        }
        keyboard::Key::Character(value)
            if !cfg!(target_arch = "wasm32")
                && command
                && value.eq_ignore_ascii_case("n") =>
        {
            Some(Message::NewProject)
        }
        keyboard::Key::Character(value)
            if command && value.eq_ignore_ascii_case("o") =>
        {
            Some(Message::OpenProject)
        }
        keyboard::Key::Character(value)
            if command && value.eq_ignore_ascii_case("s") =>
        {
            Some(if modifiers.shift() {
                Message::SaveProjectAs
            } else {
                Message::SaveProject
            })
        }
        keyboard::Key::Character(value)
            if command
                && modifiers.shift()
                && value.eq_ignore_ascii_case("z") =>
        {
            Some(Message::Redo)
        }
        keyboard::Key::Character(value)
            if command && value.eq_ignore_ascii_case("z") =>
        {
            Some(Message::Undo)
        }
        keyboard::Key::Character(value)
            if command && value.eq_ignore_ascii_case("y") =>
        {
            Some(Message::Redo)
        }
        keyboard::Key::Named(keyboard::key::Named::Delete) => {
            Some(Message::DeleteSelected)
        }
        keyboard::Key::Named(keyboard::key::Named::Escape) => {
            Some(Message::CancelInteraction)
        }
        _ => None,
    }
}

pub(super) fn text_format_shortcut(
    key: &keyboard::Key,
    modifiers: keyboard::Modifiers,
) -> Option<Message> {
    if !super::command::pressed(modifiers) || modifiers.alt() {
        return None;
    }
    match key.as_ref() {
        keyboard::Key::Character("b" | "B") => Some(Message::ToggleTextBold),
        keyboard::Key::Character("i" | "I") => Some(Message::ToggleTextItalic),
        keyboard::Key::Character("u" | "U") => {
            Some(Message::ToggleTextUnderline)
        }
        _ => None,
    }
}

impl FastFill {
    pub(super) fn canvas_text_editable(&self) -> bool {
        self.browser_text.is_none() && !self.phone.is_open()
    }

    pub(super) fn cancel_interaction(&mut self) {
        #[cfg(target_arch = "wasm32")]
        if self.browser_text.take().is_some() {
            super::web_text::close();
        }
        self.clear_font_size_input();
        self.clear_stroke_width_input();
        self.annotations_mut().cancel();
        self.dragged_page = None;
        self.input_epoch = self.input_epoch.wrapping_add(1);
    }

    pub(super) fn accept_text(&mut self) {
        self.finish_font_size_input();
        self.finish_stroke_width_input();
        #[cfg(target_arch = "wasm32")]
        if self.browser_text.take().is_some() {
            self.replace_browser_text(&super::web_text::close());
        }
        self.sync_text();
        if self.annotations_mut().accept_text() {
            self.input_epoch = self.input_epoch.wrapping_add(1);
        }
    }

    fn sync_text(&mut self) -> bool {
        !self.annotations().has_text_edit()
            || self.sync_text_value(&self.text_content.text())
    }

    fn sync_text_value(&mut self, content: &str) -> bool {
        let Some((_, _, format, scale)) = self.annotations().text_edit() else {
            return true;
        };
        let size = measure_text(content, format, scale);
        self.annotations_mut().update_text(content, size)
    }

    fn prepare_text_editor(&mut self, point: PagePoint, at_end: bool) -> bool {
        let Some((content, _, _, scale)) = self.annotations().text_edit()
        else {
            return false;
        };
        self.text_content = text_editor::Content::with_text(content);
        if at_end {
            self.text_content.perform(text_editor::Action::Move(
                text_editor::Motion::DocumentEnd,
            ));
        } else if let Some(annotation) = self.annotations().text_preview() {
            self.text_content.move_to(super::text::cursor_at(
                &annotation,
                point,
                scale,
            ));
        }
        true
    }

    pub(super) fn edit_text(&mut self, action: text_editor::Action) {
        if !self.canvas_text_editable() {
            return;
        }
        self.finish_font_size_input();
        let before = self.text_content.text();
        let cursor = self.text_content.cursor();
        self.text_content.perform(action);
        if !self.validate_text_edit(&self.text_content.text()) {
            self.text_content = text_editor::Content::with_text(&before);
            self.text_content.move_to(cursor);
        }
    }

    fn validate_text_edit(&mut self, content: &str) -> bool {
        let too_long = content.encode_utf16().count()
            > fastfill::annotations::MAXIMUM_TEXT_LENGTH;
        if !too_long && self.sync_text_value(content) {
            return true;
        }
        self.status = if too_long {
            "Text box limit is 10,000 characters."
        } else {
            "Text exceeds the project storage budget."
        }
        .into();
        self.status_is_error = true;
        false
    }

    #[cfg(any(target_arch = "wasm32", test))]
    pub(super) fn replace_browser_text(&mut self, content: &str) -> bool {
        if self.text_content.text() == content {
            return true;
        }
        if !self.validate_text_edit(content) {
            return false;
        }
        self.text_content = text_editor::Content::with_text(content);
        true
    }

    fn undo(&mut self) {
        self.change_history(false);
    }

    fn redo(&mut self) {
        self.change_history(true);
    }

    fn change_history(&mut self, redo: bool) {
        self.clear_font_size_input();
        if self.image_picker == ImagePicker::Idle {
            let old_size = self.pages.current().size;
            match self.pages.current_mut().history(redo) {
                Ok(true) => {
                    self.input_epoch = self.input_epoch.wrapping_add(1);
                    if self.pages.current().size != old_size {
                        self.navigation.fit();
                    }
                }
                Ok(false) => {}
                Err(error) => {
                    self.status = error;
                    self.status_is_error = true;
                }
            }
        }
    }

    fn reset_rotation(&mut self) {
        if self.image_picker == ImagePicker::Idle {
            let size = page_size(self);
            self.annotations_mut().reset_rotation(size);
        }
    }

    fn select_all(&mut self) {
        if super::project_view::enabled(self)
            && !self.page_editor.is_open()
            && self.annotations().active_pointer().is_none()
        {
            self.open_menu = None;
            self.accept_text();
            self.cancel_interaction();
            self.annotations_mut().select_all();
        }
    }

    fn ask_delete_all(&mut self) {
        self.accept_text();
        if self.image_picker == ImagePicker::Idle
            && self.annotations().active_pointer().is_none()
            && !self.annotations().is_empty()
        {
            self.confirm_delete_all = true;
        }
    }

    fn begin_interaction(
        &mut self,
        pointer: Pointer,
        point: PagePoint,
        scale: f32,
    ) {
        if self.image_picker == ImagePicker::Idle {
            let size = page_size(self);
            let modifiers = self.modifiers;
            if self
                .annotations_mut()
                .begin_interaction(pointer, point, size, scale, modifiers)
            {
                super::snap::place_mark(self, pointer, point, scale);
            }
        }
    }
}

pub(super) fn update(state: &mut FastFill, message: Message) -> Task<Message> {
    if super::notice::update(state, &message) {
        return Task::none();
    }
    let task = if let Some(task) = worker_update(state, &message) {
        task
    } else {
        if let Err(error) =
            state.pages.synchronize_storage(&state.project.header)
        {
            state.status = error;
            state.status_is_error = true;
            super::notice::synchronize(state);
            return Task::none();
        }
        update_inner(state, message)
    };
    state.pages.prune_history();
    #[cfg(target_arch = "wasm32")]
    if state.browser_text.is_some() {
        super::web_text::set_visible(
            !state.phone.is_open()
                && state.open_menu.is_none()
                && !state.palette.open
                && !state.show_shortcuts,
            state.font_size_input.is_none()
                && state.stroke_width_input.is_none(),
        );
    }
    let rejected = state.pages.take_storage_rejection();
    if let Err(error) = state.pages.synchronize_storage(&state.project.header) {
        state.status = error;
        state.status_is_error = true;
    }
    if rejected {
        state.status =
            "Edit exceeds the project storage budget; previous content kept."
                .into();
        state.status_is_error = true;
    }
    super::notice::synchronize(state);
    Task::batch([
        task,
        super::pdf_preview::schedule(state),
        super::snap::synchronize(state),
    ])
}

fn worker_update(
    state: &mut FastFill,
    message: &Message,
) -> Option<Task<Message>> {
    match message {
        Message::PdfPreviewReady(id, result) => {
            super::pdf_preview::finish(state, *id, result);
            Some(Task::none())
        }
        Message::SmartSnap(super::snap::Event::Ready(..)) => {
            super::snap::update(state, message);
            Some(Task::none())
        }
        Message::PageEdit(super::page_edit::Event::Ready(..)) => {
            super::page_edit::update(state, message)
        }
        Message::ProjectOpened(..) | Message::ProjectSaved(..) => {
            let task = super::project::update(state, message);
            #[cfg(not(target_arch = "wasm32"))]
            super::recovery::synchronize(state);
            task
        }
        Message::ImagePicked(..) => super::pages::update(state, message),
        Message::PdfImported(..)
        | Message::PdfProgress(..)
        | Message::PdfStage(..) => super::pdf::update(state, message),
        Message::PdfExported(..) | Message::PdfExportProgress(..) => {
            super::export::update(state, message)
        }
        #[cfg(not(target_arch = "wasm32"))]
        Message::Recovery(_) => super::recovery::update(state, message),
        #[cfg(all(feature = "native-camera", not(target_arch = "wasm32")))]
        Message::Camera(
            super::camera::Event::Start(_)
            | super::camera::Event::Discover(..)
            | super::camera::Event::Devices(..)
            | super::camera::Event::Modes(..)
            | super::camera::Event::Frame(..)
            | super::camera::Event::Uploaded(..)
            | super::camera::Event::Framed(..)
            | super::camera::Event::Prepared(..),
        ) => super::camera::update(state, message),
        #[cfg(target_arch = "wasm32")]
        Message::BrowserCamera(super::web_camera::Event::Finished(..)) => {
            super::web_camera::update(state, message)
        }
        #[cfg(target_arch = "wasm32")]
        Message::BrowserClipboard(
            event @ super::web_clipboard::Event::Finished { .. },
        ) => Some(super::web_clipboard::update(state, event.clone())),
        _ => None,
    }
}

fn update_inner(state: &mut FastFill, message: Message) -> Task<Message> {
    let message = match message {
        Message::KeyboardShortcut(shortcut) => {
            if super::phone::consume_shortcut(state, &shortcut) {
                return Task::none();
            }
            *shortcut
        }
        message => message,
    };
    #[cfg(target_arch = "wasm32")]
    if let Message::BrowserText(id, event) = message {
        super::web_text::update(state, id, event);
        return Task::none();
    }
    #[cfg(target_arch = "wasm32")]
    if matches!(message, Message::FocusLost) && state.browser_text.is_some() {
        // The native textarea takes focus away from the canvas.
        state.modifiers = DragModifiers::default();
        return Task::none();
    }
    #[cfg(target_arch = "wasm32")]
    let message = if let Message::BrowserResized(size) = message {
        if let Some(task) = super::phone::resize(state, size) {
            return task;
        }
        if state.browser_text.is_some() {
            return Task::none();
        }
        Message::ViewportResized
    } else {
        message
    };
    #[cfg(not(target_arch = "wasm32"))]
    if matches!(
        message,
        Message::SetTool(_)
            | Message::SetColor(_)
            | Message::SendToBack
            | Message::BringToFront
            | Message::DeleteSelected
            | Message::AskDeleteAll
    ) {
        super::touch_cursor::trace(format_args!("action {message:?}"));
    }
    if let Message::SystemThemeChanged(mode) = &message {
        // Iced 0.14 leaves Linux's previous theme when the portal resets it.
        // Override only that case; native theme following owns every other.
        state.theme_override = (cfg!(target_os = "linux")
            && *mode == iced::theme::Mode::None)
            .then(|| <iced::Theme as iced::theme::Base>::default(*mode));
        return Task::none();
    }
    if let Some(task) = super::phone::update(state, &message) {
        return task;
    }
    if let Some(task) = foreground_panel(state, &message) {
        return task;
    }
    let message = match message {
        Message::ToggleMenu(kind) => {
            super::menu::toggle(state, kind);
            return Task::none();
        }
        Message::CloseMenu => {
            state.open_menu = None;
            return Task::none();
        }
        Message::MenuAction(action) => {
            state.open_menu = None;
            return update(state, *action);
        }
        Message::CancelInteraction if state.open_menu.is_some() => {
            state.open_menu = None;
            return Task::none();
        }
        other => other,
    };
    #[cfg(all(feature = "native-camera", not(target_arch = "wasm32")))]
    if let Some(task) = super::camera::update(state, &message) {
        return task;
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(task) = super::web_camera::update(state, &message) {
        return task;
    }
    if super::snap::update(state, &message) {
        return Task::none();
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(task) = super::recovery::update(state, &message) {
        return task;
    }
    let task = update_editor(state, message);
    #[cfg(not(target_arch = "wasm32"))]
    super::recovery::synchronize(state);
    task
}

pub(super) fn can_open_panel(state: &FastFill) -> bool {
    #[cfg(all(feature = "native-camera", not(target_arch = "wasm32")))]
    if state.camera.is_open() {
        return false;
    }
    #[cfg(target_arch = "wasm32")]
    if state.browser_camera.is_some() {
        return false;
    }
    super::project_view::enabled(state)
        && !state.show_shortcuts
        && !state.palette.open
        && !state.page_editor.is_open()
        && state.annotations().active_pointer().is_none()
}

// These panels are exclusive. Worker messages already reached their owners.
type PanelHandler = fn(&mut FastFill, &Message) -> Option<Task<Message>>;

fn foreground_panel(
    state: &mut FastFill,
    message: &Message,
) -> Option<Task<Message>> {
    let active: Option<PanelHandler> = if state.project.name_draft.is_some() {
        Some(super::project::rename_update)
    } else if state.palette.open {
        Some(super::palette::update)
    } else if state.show_shortcuts {
        Some(super::help::update)
    } else {
        None
    };
    if let Some(active) = active {
        match message {
            Message::FocusLost => state.modifiers = DragModifiers::default(),
            Message::ModifiersChanged(modifiers) => {
                state.modifiers = *modifiers;
            }
            _ => return active(state, message),
        }
        return Some(Task::none());
    }
    match message {
        Message::RenameProject(_) => {
            super::project::rename_update(state, message)
        }
        Message::Palette(_) => super::palette::update(state, message),
        Message::ShowShortcuts => super::help::update(state, message),
        _ => None,
    }
}

pub(super) fn restore_inline_focus(state: &FastFill) -> Task<Message> {
    if state.font_size_input.is_some() {
        iced::widget::operation::focus("font-size-input")
    } else if state.stroke_width_input.is_some() {
        iced::widget::operation::focus("stroke-width-input")
    } else {
        super::text_controls::resume_text(state)
    }
}

fn update_editor(state: &mut FastFill, message: Message) -> Task<Message> {
    if let Some(task) = super::page_edit::update(state, &message) {
        return task;
    }
    if let Some(task) = super::export::update(state, &message) {
        return task;
    }
    if let Some(task) = super::pdf::update(state, &message) {
        return task;
    }
    if let Some(task) = super::project::update(state, &message) {
        return task;
    }
    if let Some(task) = super::pages::update(state, &message) {
        return task;
    }
    #[cfg(target_arch = "wasm32")]
    if let Message::BrowserClipboard(event) = message {
        return super::web_clipboard::update(state, event);
    }
    if handle_delete_confirmation(state, &message) {
        return Task::none();
    }
    if let Some(task) = super::text_controls::update(state, &message) {
        return task;
    }
    if let Some(task) = super::stroke_controls::update(state, &message) {
        return task;
    }
    if handle_navigation(state, &message) || handle_text_format(state, &message)
    {
        return Task::none();
    }
    match message {
        Message::SetTool(tool) => switch_tool(state, tool),
        Message::SelectAll => state.select_all(),
        Message::Undo => state.undo(),
        Message::Redo => state.redo(),
        Message::ResetRotation => state.reset_rotation(),
        Message::DeleteSelected => {
            if state.image_picker == ImagePicker::Idle {
                state.annotations_mut().delete_selected();
            }
        }
        Message::AskDeleteAll => state.ask_delete_all(),
        Message::SendToBack => {
            if state.image_picker == ImagePicker::Idle {
                state.annotations_mut().send_selected_to_back();
            }
        }
        Message::BringToFront => {
            if state.image_picker == ImagePicker::Idle {
                state.annotations_mut().bring_selected_to_front();
            }
        }
        Message::SetColor(color) => {
            state.annotations_mut().set_color(color);
        }
        Message::ToggleFill => {
            if let Some(filled) = state.annotations().current_fill() {
                state.annotations_mut().set_filled(!filled);
            }
        }
        Message::TextAction(action) => state.edit_text(action),
        Message::AcceptText if state.canvas_text_editable() => {
            state.accept_text();
        }
        Message::DrawPressed(pointer, point, scale) => {
            return draw_pressed(state, pointer, point, scale);
        }
        Message::DrawMoved(pointer, point, square) => {
            state.annotations_mut().drag(pointer, point, square);
        }
        Message::DrawReleased(pointer, point, square) => {
            state.annotations_mut().finish(pointer, point, square);
        }
        Message::ModifiersChanged(modifiers) => {
            state.modifiers = modifiers;
            state.annotations_mut().constrain_square(modifiers.square);
        }
        Message::CancelInteraction => {
            let deselect = state.annotations().active_pointer().is_none()
                && !state.annotations().has_text_edit()
                && state.dragged_page.is_none();
            state.cancel_interaction();
            if deselect {
                state.annotations_mut().clear_selection();
            }
            if state.image_picker == ImagePicker::ConfirmReplace {
                state.image_picker = ImagePicker::Idle;
            }
        }
        Message::FocusLost => {
            state.accept_text();
            state.cancel_interaction();
            state.modifiers = DragModifiers::default();
        }
        // Page, project, navigation, and format handlers own these messages.
        _ => {}
    }

    Task::none()
}

fn switch_tool(state: &mut FastFill, tool: Tool) {
    if tool != Tool::Text && tool.creates_annotations() {
        state.phone.drawing_tool = tool;
    }
    let changed = state.annotations().tool() != tool;
    state.accept_text();
    state.cancel_interaction();
    let annotations = state.annotations_mut();
    annotations.set_tool(tool);
    if changed {
        annotations.clear_selection();
    }
}

pub(super) fn handle_text_format(
    state: &mut FastFill,
    message: &Message,
) -> bool {
    match message {
        Message::SetTextSize(_) => state.clear_font_size_input(),
        Message::SetTextTypeface(_)
        | Message::SetColor(_)
        | Message::ToggleTextBold
        | Message::ToggleTextItalic
        | Message::ToggleTextUnderline => state.finish_font_size_input(),
        _ => return false,
    }
    let Some(current) = state.annotations().current_text_format() else {
        return false;
    };
    // A mixed group's shared color belongs to both text and shapes.
    if matches!(message, Message::SetColor(_))
        && state.annotations().tool() == Tool::Select
        && state.annotations().selected_count() > 1
    {
        return false;
    }
    let Some(format) = changed_text_format(message, current, current) else {
        return false;
    };
    if state.annotations().has_text_edit()
        || state.annotations().selected_text_indices().is_empty()
    {
        if state.annotations_mut().set_text_format(format) && !state.sync_text()
        {
            state.annotations_mut().set_text_format(current);
            state.sync_text();
        }
    } else {
        let size = page_size(state);
        state
            .annotations_mut()
            .update_selected_text_formats(size, |text| {
                let format = changed_text_format(message, text.format, current)
                    .expect("validated format command");
                (format, measure_text(&text.text, format, 1.0))
            });
    }
    true
}

fn changed_text_format(
    message: &Message,
    mut format: super::TextFormat,
    selected: super::TextFormat,
) -> Option<super::TextFormat> {
    match message {
        Message::SetColor(color) => format.color = *color,
        Message::SetTextTypeface(typeface) => format.typeface = *typeface,
        Message::SetTextSize(font_size) => format.font_size = *font_size,
        Message::ToggleTextBold => format.bold = !selected.bold,
        Message::ToggleTextItalic => format.italic = !selected.italic,
        Message::ToggleTextUnderline => format.underline = !selected.underline,
        _ => return None,
    }
    Some(format)
}

fn draw_pressed(
    state: &mut FastFill,
    pointer: Pointer,
    point: PagePoint,
    scale: f32,
) -> Task<Message> {
    if state.image_picker != ImagePicker::Idle
        || super::pdf_preview::waiting(state)
    {
        return Task::none();
    }
    state.accept_text();
    let size = page_size(state);
    match state.annotations().tool() {
        Tool::Text => {
            let at_end =
                !state.annotations_mut().begin_text_edit(point, size, scale)
                    && super::snap::begin_text(state, point, scale);
            if !state.prepare_text_editor(point, at_end) {
                return Task::none();
            }
            #[cfg(target_arch = "wasm32")]
            if let Pointer::Touch(finger) = pointer {
                return super::web_text::open(state, finger);
            }
            return iced::widget::operation::focus(TEXT_EDITOR_ID);
        }
        _ => state.begin_interaction(pointer, point, scale),
    }
    Task::none()
}

fn handle_delete_confirmation(state: &mut FastFill, message: &Message) -> bool {
    if !state.confirm_delete_all {
        return false;
    }
    match message {
        Message::ConfirmDeleteAll => {
            state.confirm_delete_all = false;
            state.annotations_mut().delete_all();
        }
        Message::KeepAll | Message::CancelInteraction => {
            state.confirm_delete_all = false;
        }
        Message::FocusLost => {
            state.confirm_delete_all = false;
            state.cancel_interaction();
            state.modifiers = DragModifiers::default();
        }
        _ => {}
    }
    true
}

fn handle_navigation(state: &mut FastFill, message: &Message) -> bool {
    match message {
        Message::ViewportResized => {
            state.accept_text();
            state.cancel_interaction();
        }
        Message::Fit => {
            state.accept_text();
            state.cancel_interaction();
            state.navigation.fit();
        }
        Message::OneToOne(viewport) => {
            state.accept_text();
            state.cancel_interaction();
            let pixels = state.pages.current().display_size();
            state.navigation.one_to_one(pixels, *viewport);
        }
        Message::Pan(delta) => {
            state.accept_text();
            state.annotations_mut().cancel();
            state.navigation.pan_by(*delta);
        }
        Message::ZoomAt {
            factor,
            anchor,
            viewport,
        } => {
            state.accept_text();
            state.annotations_mut().cancel();
            state.navigation.zoom_at(
                *factor,
                *anchor,
                page_size(state),
                *viewport,
            );
        }
        Message::TouchGesture { delta, viewport } => {
            state.accept_text();
            state.annotations_mut().cancel();
            state.navigation.zoom_at(
                delta.zoom_factor,
                delta.zoom_anchor,
                page_size(state),
                *viewport,
            );
            state.navigation.pan_by(delta.pan);
        }
        _ => return false,
    }
    true
}
