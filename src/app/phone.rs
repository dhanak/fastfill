//! Phone workspace and sheets. Existing controllers own document commands.

use super::{FastFill, Message, controller, menu};
use crate::appearance::{self, HEADER_HEIGHT, action_button};
use crate::icons::{self, Glyph};
use fastfill::annotations::Tool;
use iced::widget::{
    Column, Space, button, column, container, grid, mouse_area, opaque, row,
    scrollable, stack, text,
};
use iced::{Element, Fill, Shrink, Size, Task};

pub(super) const CONTROL: f32 = 44.0;
const DOCK_HEIGHT: f32 = 56.0;
const TILE_HEIGHT: f32 = 156.0;
const GRID_GAP: f32 = 8.0;
const PAGE_LIST: &str = "phone-page-list";

pub(super) struct Phone {
    pub(super) drawing_tool: Tool,
    sheet: Option<Sheet>,
}

impl Default for Phone {
    fn default() -> Self {
        Self {
            drawing_tool: Tool::Rectangle,
            sheet: None,
        }
    }
}

impl Phone {
    pub(super) fn is_open(&self) -> bool {
        self.sheet.is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sheet {
    Pages { columns: usize },
    Add,
    Manage,
    Tools,
    Style,
}

#[derive(Clone, Debug)]
pub(crate) enum Event {
    Show(Sheet),
    Close,
    Choose(Box<Message>),
}

fn fits(window: Size) -> bool {
    window.width <= 600.0 || (window.width <= 960.0 && window.height <= 500.0)
}

pub(super) fn active(window: Size) -> bool {
    cfg!(target_arch = "wasm32") && fits(window)
}

pub(super) fn canvas_size(window: Size) -> Size {
    Size::new(
        window.width,
        (window.height - HEADER_HEIGHT - DOCK_HEIGHT).max(1.0),
    )
}

#[cfg(any(target_arch = "wasm32", test))]
pub(super) fn resize(
    state: &mut FastFill,
    window: Size,
) -> Option<Task<Message>> {
    if !fits(window) {
        if state.phone.is_open() {
            close(state);
        }
        return None;
    }
    if state.palette.open {
        state.palette.query.clear();
    }
    // The desktop rail cannot finish an animation while it is offscreen.
    *state.rail_motion.get_mut() = super::rail::Motion::default();
    // The browser keyboard can resize the canvas while a text field is active.
    if state.phone.is_open() || state.annotations().has_text_edit() {
        state.input_epoch = state.input_epoch.wrapping_add(1);
        if let (Some(Sheet::Pages { columns }), Sheet::Pages { columns: next }) =
            (state.phone.sheet, pages_sheet(window))
            && columns != next
        {
            state.phone.sheet = Some(Sheet::Pages { columns: next });
            return Some(scroll_to_page(state.pages.active_index(), next));
        }
        return Some(Task::none());
    }
    None
}

fn available(state: &FastFill) -> bool {
    super::project_view::enabled(state) && super::help::can_open(state)
}

pub(super) fn consume_shortcut(
    state: &mut FastFill,
    shortcut: &Message,
) -> bool {
    let Some(sheet) = state.phone.sheet else {
        return false;
    };
    match shortcut {
        Message::Undo | Message::Redo => {
            if sheet == Sheet::Style {
                state.clear_font_size_input();
                state.clear_stroke_width_input();
            }
            true
        }
        Message::DeleteSelected
        | Message::SelectAll
        | Message::ToggleTextBold
        | Message::ToggleTextItalic
        | Message::ToggleTextUnderline => true,
        _ => false,
    }
}

pub(super) fn update(
    state: &mut FastFill,
    message: &Message,
) -> Option<Task<Message>> {
    match message {
        Message::Phone(Event::Show(sheet)) => {
            if !available(state) {
                return Some(Task::none());
            }
            state.open_menu = None;
            state.phone.sheet = Some(*sheet);
            state.input_epoch = state.input_epoch.wrapping_add(1);
            let task = if let Sheet::Pages { columns } = sheet {
                scroll_to_page(state.pages.active_index(), *columns)
            } else {
                Task::none()
            };
            Some(Task::batch([
                task,
                iced_runtime::task::widget(
                    iced::advanced::widget::operation::focusable::unfocus(),
                ),
            ]))
        }
        Message::Phone(Event::Close) | Message::CancelInteraction
            if state.phone.is_open() =>
        {
            if matches!(message, Message::CancelInteraction)
                && state.phone.sheet == Some(Sheet::Style)
            {
                state.clear_font_size_input();
                state.clear_stroke_width_input();
            }
            close(state);
            Some(super::text_controls::resume_text(state))
        }
        Message::Phone(Event::Choose(command)) => {
            Some(if state.phone.is_open() && available(state) {
                close(state);
                controller::update(state, *command.clone())
            } else {
                Task::none()
            })
        }
        Message::AskDeleteAll
        | Message::NewProject
        | Message::OpenProject
        | Message::SaveProject
        | Message::SaveProjectAs
        | Message::RenameProject(_)
        | Message::ToggleMenu(_)
        | Message::ShowShortcuts
        | Message::Palette(super::palette::Event::Toggle)
            if state.phone.is_open() =>
        {
            close(state);
            None
        }
        Message::DrawPressed(..)
        | Message::DrawMoved(..)
        | Message::DrawReleased(..)
        | Message::Pan(..)
        | Message::ZoomAt { .. }
        | Message::TouchGesture { .. }
            if state.phone.is_open() =>
        {
            Some(Task::none())
        }
        _ => None,
    }
}

fn close(state: &mut FastFill) {
    if state.phone.sheet.take() == Some(Sheet::Style) {
        state.finish_font_size_input();
        state.finish_stroke_width_input();
    }
    state.input_epoch = state.input_epoch.wrapping_add(1);
}

#[allow(clippy::cast_precision_loss)] // Projects are limited to 100 pages.
fn scroll_to_page(index: usize, columns: usize) -> Task<Message> {
    iced::widget::operation::scroll_to(
        PAGE_LIST,
        scrollable::AbsoluteOffset {
            x: 0.0,
            y: (index / columns) as f32 * (TILE_HEIGHT + GRID_GAP),
        },
    )
}

fn pages_sheet(window: Size) -> Sheet {
    Sheet::Pages {
        columns: if window.width < 400.0 { 2 } else { 3 },
    }
}

fn show(sheet: Sheet) -> Message {
    Message::Phone(Event::Show(sheet))
}

fn choose(command: Message) -> Message {
    Message::Phone(Event::Choose(Box::new(command)))
}

pub(super) fn view(state: &FastFill, window: Size) -> Element<'_, Message> {
    stack![
        column![
            super::touch_cursor::wrap(header(state, window)),
            super::view::document(state),
            super::touch_cursor::wrap(dock(state)),
        ]
        .width(Fill)
        .height(Fill),
    ]
    .extend(
        state
            .phone
            .sheet
            .map(|sheet| sheet_view(state, window, sheet)),
    )
    .width(Fill)
    .height(Fill)
    .clip(true)
    .into()
}

fn header(state: &FastFill, window: Size) -> Element<'static, Message> {
    let enabled = available(state);
    let pages = button(
        text(format!(
            "Pages {}/{}",
            state.pages.active_index() + 1,
            state.pages.len()
        ))
        .size(13)
        .width(Fill)
        .height(Fill)
        .center(),
    )
    .width(92)
    .height(CONTROL)
    .padding(0)
    .on_press_maybe(enabled.then(|| show(pages_sheet(window))))
    .style(appearance::secondary_action);
    container(
        row![
            super::project_view::menu(
                state,
                (window.width - 214.0).max(CONTROL),
                CONTROL
            ),
            Space::new().width(Fill),
            pages,
            super::project_view::save(state, true, CONTROL),
            super::toolbar::sized_icon_button(
                Glyph::More,
                "More commands",
                state.open_menu == Some(menu::Kind::More),
                enabled.then_some(Message::ToggleMenu(menu::Kind::More)),
                CONTROL,
            ),
        ]
        .spacing(4)
        .align_y(iced::Alignment::Center),
    )
    .padding([6, 8])
    .width(Fill)
    .height(HEADER_HEIGHT)
    .style(container::bordered_box)
    .into()
}

fn dock(state: &FastFill) -> Element<'static, Message> {
    let enabled = available(state);
    let selected = state.annotations().tool();
    let tool = |tool: Tool, label: &'static str| {
        labeled_tool(
            tool,
            label,
            selected,
            enabled.then_some(Message::SetTool(tool)),
        )
    };
    let style = state.annotations().current_style().is_some()
        || state.annotations().current_text_format().is_some()
        || !state.annotations().is_empty();
    container(
        row![
            tool(Tool::Navigate, "Pan"),
            tool(Tool::Select, "Select"),
            tool(Tool::Text, "Text"),
            tool(state.phone.drawing_tool, "Draw"),
            action_button("Tools", enabled.then_some(show(Sheet::Tools)))
                .width(Fill)
                .height(CONTROL)
                .padding(0),
            action_button(
                "Style",
                (enabled && style).then_some(show(Sheet::Style))
            )
            .width(Fill)
            .height(CONTROL)
            .padding(0),
        ]
        .spacing(4),
    )
    .padding([6, 8])
    .width(Fill)
    .height(DOCK_HEIGHT)
    .style(container::bordered_box)
    .into()
}

fn labeled_tool(
    tool: Tool,
    label: &'static str,
    selected: Tool,
    command: Option<Message>,
) -> Element<'static, Message> {
    button(
        column![
            icons::view::<Message>(
                Glyph::Tool(tool),
                tool == selected,
                command.is_some()
            ),
            text(label).size(11),
        ]
        .align_x(iced::Alignment::Center)
        .width(Fill),
    )
    .width(Fill)
    .height(CONTROL)
    .padding(2)
    .on_press_maybe(command)
    .style(move |theme, status| {
        appearance::tool_button(theme, status, tool == selected)
    })
    .into()
}

fn sheet_view(
    state: &FastFill,
    window: Size,
    sheet: Sheet,
) -> Element<'_, Message> {
    let close = Message::Phone(Event::Close);
    let width = (window.width - 16.0).min(520.0);
    let (title, body) = match sheet {
        Sheet::Pages { columns } => ("Pages", page_grid(state, columns)),
        Sheet::Add => ("Add page", page_actions(state, true)),
        Sheet::Manage => ("Manage page", page_actions(state, false)),
        Sheet::Tools => ("Tools", tool_grid(state)),
        Sheet::Style => (
            "Style",
            list(
                Column::with_children(super::toolbar::phone_options(
                    state,
                    CONTROL,
                    width - 16.0,
                ))
                .spacing(GRID_GAP),
            )
            .height(Shrink)
            .into(),
        ),
    };
    let mut heading = row![text(title).size(17).width(Fill)];
    if matches!(sheet, Sheet::Pages { .. }) {
        heading = heading
            .push(action_button("Add", Some(show(Sheet::Add))).height(CONTROL))
            .push(
                action_button("Manage", Some(show(Sheet::Manage)))
                    .height(CONTROL),
            );
    } else if matches!(sheet, Sheet::Add | Sheet::Manage) {
        heading = heading.push(
            action_button("Pages", Some(show(pages_sheet(window))))
                .height(CONTROL),
        );
    }
    let heading = heading
        .push(action_button("Close", Some(close.clone())).height(CONTROL))
        .spacing(4)
        .align_y(iced::Alignment::Center);
    let height = if window.height <= 500.0 {
        window.height - 16.0
    } else if sheet == Sheet::Style {
        (window.height - HEADER_HEIGHT - 8.0).min(620.0)
    } else {
        (window.height * 0.72).min(520.0)
    }
    .max(1.0);
    let panel = container(column![heading, body].spacing(GRID_GAP))
        .width(width)
        .max_height(height)
        .height(if sheet == Sheet::Style {
            Shrink
        } else {
            height.into()
        })
        .padding(8)
        .style(container::bordered_box);
    let panel = container(opaque(panel))
        .width(Fill)
        .height(Fill)
        .align_x(iced::Alignment::Center)
        .align_y(iced::alignment::Vertical::Bottom)
        .padding(8);
    let scrim = container(Space::new().width(Fill).height(Fill))
        .style(appearance::modal_scrim);
    modal(
        mouse_area(scrim)
            .on_press(close)
            .on_scroll(|_| Message::ModalBackdrop)
            .into(),
        panel.into(),
    )
}

pub(super) fn modal<'a>(
    backdrop: Element<'a, Message>,
    panel: Element<'a, Message>,
) -> Element<'a, Message> {
    // Share one finger tracker between panel and backdrop. A scroll consumed
    // by the panel must never turn into a backdrop tap when the finger lifts.
    super::touch_cursor::wrap(
        stack![super::touch_cursor::mouse_only(opaque(backdrop)), panel]
            .width(Fill)
            .height(Fill)
            .into(),
    )
}

fn page_grid(state: &FastFill, columns: usize) -> Element<'_, Message> {
    let active = state.pages.active_index();
    let tiles = state.pages.iter().enumerate().map(|(index, page)| {
        button(super::rail::thumbnail(page, index + 1, index == active))
            .width(Fill)
            .height(TILE_HEIGHT)
            .padding(0)
            .style(button::text)
            .on_press(choose(Message::SelectPage(index)))
            .into()
    });
    list(
        grid(tiles)
            .columns(columns)
            .height(Shrink)
            .spacing(GRID_GAP),
    )
    .id(PAGE_LIST)
    .into()
}

fn page_actions(state: &FastFill, adding: bool) -> Element<'static, Message> {
    let action = |label, command, enabled: bool| {
        action_button(label, enabled.then(|| choose(command)))
            .height(CONTROL)
            .width(Fill)
    };
    let actions = if adding {
        let list = column![
            action("Add image", Message::AddPage, state.pages.can_add()),
            action(
                "Import PDF",
                Message::ImportPdf,
                state.pages.pdf_capacity() > 0
            ),
        ];
        #[cfg(target_arch = "wasm32")]
        let list = list.push(action(
            "Camera",
            Message::BrowserCamera(super::web_camera::Event::Begin),
            super::web_camera::can_open(state),
        ));
        list
    } else {
        let active = state.pages.active_index();
        column![
            action(
                "Edit page",
                Message::PageEdit(super::page_edit::Event::Begin),
                state.image().is_some()
            ),
            action("Replace image", Message::AskReplacePage, true),
            action("Move earlier", Message::MovePageLeft, active > 0),
            action(
                "Move later",
                Message::MovePageRight,
                active + 1 < state.pages.len()
            ),
            action("Delete page", Message::AskDeletePage, true)
                .style(appearance::destructive_action),
        ]
    };
    list(actions.spacing(GRID_GAP)).into()
}

fn tool_grid(state: &FastFill) -> Element<'static, Message> {
    let selected = state.annotations().tool();
    let tools = Tool::ALL.into_iter().map(|tool| {
        labeled_tool(
            tool,
            tool.label(),
            selected,
            Some(choose(Message::SetTool(tool))),
        )
    });
    list(grid(tools).columns(3).height(Shrink).spacing(GRID_GAP)).into()
}

fn list<'a>(
    content: impl Into<Element<'a, Message>>,
) -> scrollable::Scrollable<'a, Message> {
    scrollable(super::touch_cursor::mouse_only(content.into()))
        .width(Fill)
        .height(Fill)
}

#[cfg(test)]
mod tests;
