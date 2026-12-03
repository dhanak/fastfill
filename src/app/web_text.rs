//! Native browser inputs for the phone keyboard.

use super::{FastFill, Message};
use fastfill::annotations::MAXIMUM_TEXT_LENGTH;
use iced::{Task, futures::channel::mpsc};
use wasm_bindgen::{JsValue, closure::Closure, prelude::wasm_bindgen};

#[wasm_bindgen(module = "/web/text.mjs")]
extern "C" {
    #[wasm_bindgen(js_name = openTextEditor)]
    fn open_editor(
        value: &str,
        caret: usize,
        limit: usize,
        finger: u64,
        notify: JsValue,
    );
    #[wasm_bindgen(js_name = openProjectNameEditor)]
    fn open_name_editor(value: &str, notify: JsValue);
    #[wasm_bindgen(js_name = closeTextEditor)]
    pub(super) fn close() -> String;
    #[wasm_bindgen(js_name = showTextEditor)]
    pub(super) fn set_visible(visible: bool, restore_focus: bool);
    #[wasm_bindgen(js_name = restoreText)]
    fn restore_text(rejected: &str, previous: &str, message: &str);
    #[wasm_bindgen(js_name = showTextError)]
    fn set_error(message: &str);
}

#[derive(Clone, Debug)]
pub(crate) enum Event {
    Input(String),
    Accept(String),
    Cancel,
}

pub(super) fn open(state: &mut FastFill, finger: u64) -> Task<Message> {
    let id = state.project.request_id();
    state.browser_text = Some(id);
    let value = state.text_content.text();
    let position = state.text_content.cursor().position;
    // Iced counts UTF-8 bytes within a line. Textarea uses UTF-16 offsets
    // across the whole value with normalized line endings.
    let caret = state
        .text_content
        .lines()
        .take(position.line + 1)
        .enumerate()
        .map(|(index, line)| {
            if index == position.line {
                let end = line.text.floor_char_boundary(position.column);
                line.text[..end].encode_utf16().count()
            } else {
                line.text.encode_utf16().count() + 1
            }
        })
        .sum();
    let (notify, task) = editor_events(id);
    open_editor(&value, caret, MAXIMUM_TEXT_LENGTH, finger, notify);
    task
}

pub(super) fn open_project_name(state: &mut FastFill) -> Task<Message> {
    let id = state.project.request_id();
    state.project.browser_name = Some(id);
    let (notify, task) = editor_events(id);
    let name = state.project.name_draft.as_deref().unwrap_or_default();
    open_name_editor(name, notify);
    task
}

fn editor_events(id: u64) -> (JsValue, Task<Message>) {
    let (sender, events) = mpsc::unbounded();
    let notify = Closure::<dyn FnMut(u8, String)>::new(move |kind, value| {
        let event = match kind {
            0 => Event::Input(value),
            1 => Event::Accept(value),
            2 => Event::Cancel,
            _ => {
                sender.close_channel();
                return;
            }
        };
        let _ = sender.unbounded_send(event);
    });
    (
        notify.into_js_value(),
        Task::run(events, move |event| Message::BrowserText(id, event)),
    )
}

pub(super) fn update(state: &mut FastFill, id: u64, event: Event) {
    if state.project.browser_name == Some(id) {
        match event {
            Event::Accept(name) => {
                let name = super::project::validated_name(&name);
                if let Err(error) = super::project::confirm_name(state, name) {
                    set_error(error);
                }
            }
            Event::Cancel => super::project::close_name(state),
            Event::Input(_) => {}
        }
        return;
    }
    if state.browser_text != Some(id) {
        return;
    }
    match event {
        Event::Input(value) => {
            if !state.replace_browser_text(&value) {
                restore_text(&value, &state.text_content.text(), &state.status);
            }
        }
        Event::Accept(_) => state.accept_text(),
        Event::Cancel => state.cancel_interaction(),
    }
}
