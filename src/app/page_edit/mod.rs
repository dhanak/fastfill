//! Pending page corrections stay separate from committed page/history state.

mod canvas;
mod preview;
mod view;
pub(crate) mod viewer;

pub(super) use view::{view, warning};

use super::{FastFill, ImagePicker, Message};
use fastfill::correction::{PageCorrection, corrected_dimensions};
use fastfill::project::{CropQuad, NormalizedPoint, PageFilterMode};
use iced::Task;
use iced::widget::image::Handle;
use preview::{Input, Original, Preview};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct PageEditor {
    draft: Option<Draft>,
    running: Option<Job>,
    warning: Option<String>,
}

struct Draft {
    id: u64,
    page: uuid::Uuid,
    settings: PageCorrection,
    original: Option<Arc<Original>>,
    ready: Option<Arc<Preview>>,
    error: Option<String>,
    notice: Option<String>,
    revision: u64,
    viewer: viewer::Viewer,
}

struct Job {
    id: u64,
    session: u64,
    settings: PageCorrection,
    auto_frame: bool,
    revision: u64,
}

#[derive(Clone, Debug)]
pub(crate) enum Event {
    Begin,
    Cancel,
    Accept,
    FullFrame,
    AutoFrame,
    Rotate(i32),
    Mode(PageFilterMode),
    Brightness(i32),
    Contrast(i32),
    Corner(usize, NormalizedPoint),
    View(viewer::Event),
    Ready(u64, Result<Arc<Preview>, String>),
    DismissWarning,
}

impl PageEditor {
    pub(super) const fn is_open(&self) -> bool {
        self.draft.is_some()
    }

    fn is_framing(&self) -> bool {
        self.running.as_ref().is_some_and(|job| {
            job.auto_frame
                && self
                    .draft
                    .as_ref()
                    .is_some_and(|draft| draft.id == job.session)
        })
    }
}

pub(super) fn update(
    state: &mut FastFill,
    message: &Message,
) -> Option<Task<Message>> {
    if let Message::PageEdit(event) = message {
        return Some(match event {
            Event::Begin => begin(state, None),
            Event::Ready(id, result) => ready(state, *id, result),
            Event::DismissWarning => {
                state.page_editor.warning = None;
                Task::none()
            }
            _ if state.page_editor.is_open() => edit(state, event),
            _ => Task::none(),
        });
    }
    if !state.page_editor.is_open() {
        if matches!(
            message,
            Message::Undo
                | Message::Redo
                | Message::NewProject
                | Message::OpenProject
        ) {
            state.page_editor.warning = None;
        }
        return None;
    }
    match message {
        Message::CancelInteraction => cancel(state),
        Message::FocusLost | Message::ViewportResized => {
            state.input_epoch = state.input_epoch.wrapping_add(1);
            state.modifiers = super::DragModifiers::default();
            if let Some(draft) = &mut state.page_editor.draft {
                draft.viewer.comparing = false;
            }
        }
        Message::ModifiersChanged(modifiers) => state.modifiers = *modifiers,
        Message::CloseRequested(_) => {
            if let Some(draft) = &mut state.page_editor.draft {
                draft.notice =
                    Some("Accept or cancel page edits before closing.".into());
            }
        }
        _ => {}
    }
    // Main document controls cannot mutate the page behind the editor.
    Some(Task::none())
}

pub(super) fn begin(
    state: &mut FastFill,
    crop: Option<CropQuad>,
) -> Task<Message> {
    if state.page_editor.is_open()
        || !state.project.is_idle()
        || state.image_picker != ImagePicker::Idle
        || state.image().is_none()
        || state.confirm_delete_all
        || state.confirm_delete_page
        || state.dragged_page.is_some()
    {
        return Task::none();
    }
    state.accept_text();
    state.cancel_interaction();
    state.page_editor.warning = None;
    let mut settings = PageCorrection::from(&state.pages.current().metadata);
    if let Some(crop) = crop.filter(|crop| crop.is_valid()) {
        settings.crop = crop;
    }
    state.page_editor.draft = Some(Draft {
        id: state.project.request_id(),
        page: state.pages.current().metadata.id,
        settings,
        original: None,
        ready: None,
        error: None,
        notice: None,
        revision: 0,
        viewer: viewer::Viewer::default(),
    });
    schedule(state)
}

fn cancel(state: &mut FastFill) {
    state.page_editor.draft = None;
    state.input_epoch = state.input_epoch.wrapping_add(1);
    state.status = "Page edits canceled; page unchanged.".into();
    state.status_is_error = false;
}

fn edit(state: &mut FastFill, event: &Event) -> Task<Message> {
    if matches!(event, Event::Cancel) {
        cancel(state);
        return Task::none();
    }
    if matches!(event, Event::Accept) {
        accept(state);
        return Task::none();
    }
    if matches!(event, Event::AutoFrame) {
        state
            .page_editor
            .draft
            .as_mut()
            .unwrap()
            .viewer
            .select(viewer::Mode::Frame);
        return auto_frame(state);
    }
    let draft = state.page_editor.draft.as_mut().expect("active page edit");
    if let Event::View(event) = event {
        draft.viewer.update(event);
        return Task::none();
    }
    let metadata = &state.pages.current().metadata;
    let mut settings = draft.settings;
    match event {
        Event::FullFrame => settings.crop = CropQuad::default(),
        Event::Rotate(delta) => {
            settings.rotation_quarter_turns =
                (settings.rotation_quarter_turns.rem_euclid(4)
                    + delta.rem_euclid(4))
                .rem_euclid(4);
        }
        Event::Mode(mode) => settings.filter.mode = *mode,
        Event::Brightness(value) => settings.brightness = *value,
        Event::Contrast(value) => settings.filter.contrast = *value,
        Event::Corner(index, point) => {
            let rectangular = metadata.source_pdf.is_some()
                && settings.crop.is_axis_aligned();
            let Some(crop) =
                drag_corner(settings.crop, *index, *point, rectangular)
            else {
                return Task::none();
            };
            settings.crop = crop;
        }
        _ => return Task::none(),
    }
    let valid = corrected_dimensions(
        u32::try_from(metadata.source_pixel_width).unwrap_or(0),
        u32::try_from(metadata.source_pixel_height).unwrap_or(0),
        settings,
    );
    if let Err(error) = valid {
        draft.error = Some(error.to_string());
        return Task::none();
    }
    draft.error = None;
    draft.notice = None;
    let geometry_changed = settings.crop != draft.settings.crop
        || settings.rotation_quarter_turns
            != draft.settings.rotation_quarter_turns;
    match event {
        Event::FullFrame | Event::Rotate(_) | Event::Corner(_, _) => {
            draft.viewer.select(viewer::Mode::Frame);
        }
        Event::Mode(_) | Event::Brightness(_) | Event::Contrast(_) => {
            draft.viewer.select(viewer::Mode::Preview);
        }
        _ => {}
    }
    if geometry_changed {
        if matches!(event, Event::Corner(_, _)) {
            draft.viewer.crop_dragged();
        } else {
            draft.viewer.geometry_changed();
        }
    }
    draft.settings = settings;
    // Even a no-op Full frame or an edit reverted to its prior value wins
    // over a framing request that started before the manual action.
    draft.revision = draft.revision.wrapping_add(1);
    schedule(state)
}

fn drag_corner(
    crop: CropQuad,
    index: usize,
    point: NormalizedPoint,
    rectangular: bool,
) -> Option<CropQuad> {
    let mut points = crop.points();
    *points.get_mut(index)? = point;
    if rectangular {
        // Move the adjacent corners along the two edges meeting this corner.
        points[3 - index].x = point.x;
        points[index ^ 1].y = point.y;
    }
    let [top_left, top_right, bottom_right, bottom_left] = points;
    let crop = CropQuad {
        top_left,
        top_right,
        bottom_right,
        bottom_left,
    };
    // Crossing either edge would change the winding or flip the crop.
    (!rectangular || crop.is_axis_aligned()).then_some(crop)
}

fn auto_frame(state: &mut FastFill) -> Task<Message> {
    if state.page_editor.running.is_some() {
        return Task::none();
    }
    let draft = state.page_editor.draft.as_mut().expect("active edit");
    let Some(original) = &draft.original else {
        return Task::none();
    };
    let job = Job {
        id: state.project.request_id(),
        session: draft.id,
        settings: draft.settings,
        auto_frame: true,
        revision: draft.revision,
    };
    let task =
        preview::task(job.id, Input::Frame(original.clone()), job.settings);
    state.page_editor.running = Some(job);
    state.input_epoch = state.input_epoch.wrapping_add(1);
    draft.error = None;
    draft.notice = None;
    task
}

fn schedule(state: &mut FastFill) -> Task<Message> {
    let Some(draft) = &state.page_editor.draft else {
        return Task::none();
    };
    if state.page_editor.running.is_some()
        || draft.error.is_some()
        || draft
            .ready
            .as_ref()
            .is_some_and(|p| p.settings == draft.settings)
    {
        return Task::none();
    }
    let input = if let Some(ready) = &draft.ready {
        Input::Cached(ready.clone())
    } else if let Some(original) = &draft.original {
        Input::Decoded(original.clone())
    } else {
        Input::Image(state.image().expect("page has an image").handle.clone())
    };
    let job = Job {
        id: state.project.request_id(),
        session: draft.id,
        settings: draft.settings,
        auto_frame: false,
        revision: draft.revision,
    };
    let task = preview::task(job.id, input, job.settings);
    state.page_editor.running = Some(job);
    task
}

fn ready(
    state: &mut FastFill,
    id: u64,
    result: &Result<Arc<Preview>, String>,
) -> Task<Message> {
    if state
        .page_editor
        .running
        .as_ref()
        .is_none_or(|job| job.id != id)
    {
        return Task::none();
    }
    let job = state
        .page_editor
        .running
        .take()
        .expect("matching preview job");
    if let Some(draft) = &mut state.page_editor.draft
        && draft.id == job.session
    {
        let current = draft.settings == job.settings
            && (!job.auto_frame || draft.revision == job.revision);
        if job.auto_frame && !current {
            draft.notice = Some(
                "Manual changes kept. Press Auto frame again to reapply \
                 the suggestion."
                    .into(),
            );
        }
        match result {
            Ok(preview) => {
                draft.original = Some(preview.original.clone());
                if current {
                    if job.auto_frame {
                        if preview.settings.crop != draft.settings.crop {
                            draft.viewer.geometry_changed();
                        }
                        draft.settings = preview.settings;
                        draft.notice.clone_from(&preview.notice);
                    }
                    draft.ready = Some(preview.clone());
                    draft.error = None;
                }
            }
            Err(error) if current => {
                if job.auto_frame {
                    draft.notice = Some(format!(
                        "Auto frame failed ({error}). \
                         Crop unchanged; adjust corners manually."
                    ));
                } else {
                    draft.error = Some(error.clone());
                }
            }
            Err(_) => {}
        }
    }
    schedule(state)
}

fn accept(state: &mut FastFill) {
    if state.page_editor.is_framing() {
        return;
    }
    let draft = state.page_editor.draft.as_ref().expect("active edit");
    let Some(preview) = draft.ready.as_ref().filter(|preview| {
        preview.settings == draft.settings && draft.error.is_none()
    }) else {
        return;
    };
    if state.pages.current().metadata.id != draft.page {
        return;
    }
    if let Handle::Rgba { width, height, .. } = &preview.handle
        && !state.pages.fits_correction(*width, *height)
    {
        state.page_editor.draft.as_mut().unwrap().error =
            Some("Project images exceed the 200 MP memory limit.".into());
        return;
    }
    let old_size = state.pages.current().size;
    match state
        .pages
        .current_mut()
        .accept_correction(draft.settings, preview.handle.clone())
    {
        Ok(moved) => {
            state.page_editor.draft = None;
            if moved > 0 {
                state.page_editor.warning = Some(format!(
                    "{moved} annotation(s) moved back within reach. \
                     Undo restores their positions."
                ));
            }
            if state.pages.current().size != old_size {
                state.navigation.fit();
            }
            state.input_epoch = state.input_epoch.wrapping_add(1);
            state.status = "Page corrections accepted.".into();
            state.status_is_error = false;
        }
        Err(error) => {
            state.page_editor.draft.as_mut().expect("active edit").error =
                Some(error);
        }
    }
}

#[cfg(test)]
mod tests;
