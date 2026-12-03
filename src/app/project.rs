//! Project identity and transactional file-workflow state.

use super::pages::Pages;
use super::project_io::{OpenedProject, SaveReceipt, SaveSnapshot};
use super::{FastFill, ImagePicker, Message};
use fastfill::project::{Project, encode_editor_page};
use iced::Task;
use std::path::PathBuf;
use std::sync::Arc;
use time::OffsetDateTime;
use uuid::Uuid;

const DEFAULT_NAME: &str = "Untitled.docscan";
const DEFAULT_TITLE: &str = "Untitled document";
pub(super) const NAME_INPUT_ID: &str = "project-name-input";

#[derive(Clone, Copy, Debug)]
pub(super) enum LeaveAction {
    New,
    Open,
    Close(iced::window::Id),
}

#[derive(Debug, Default)]
pub(super) enum Operation {
    #[default]
    Idle,
    #[cfg(not(target_arch = "wasm32"))]
    Recovering,
    #[cfg(not(target_arch = "wasm32"))]
    ClosingRecovery,
    Confirm(LeaveAction),
    Opening(u64),
    ImportingPdf {
        id: u64,
        cancel: Arc<std::sync::atomic::AtomicBool>,
        progress: f32,
    },
    WarnCroppedPdfExport,
    ExportingPdf {
        id: u64,
        cancel: Arc<std::sync::atomic::AtomicBool>,
        progress: f32,
    },
    Saving {
        id: u64,
        identity: Vec<(Uuid, u64)>,
        leave: Option<LeaveAction>,
        updated: OffsetDateTime,
    },
}

type SavedIdentity = (Vec<(Uuid, u64)>, String, String);

impl Operation {
    #[cfg(test)]
    fn request_id(&self) -> Option<u64> {
        match self {
            Self::Opening(id) | Self::Saving { id, .. } => Some(*id),
            _ => None,
        }
    }
}

pub(super) struct ProjectSession {
    pub(super) header: Project,
    pub(super) name: String,
    pub(super) path: Option<PathBuf>,
    pub(super) directory: Option<PathBuf>,
    pub(super) operation: Operation,
    pub(super) name_draft: Option<String>,
    #[cfg(target_arch = "wasm32")]
    pub(super) browser_name: Option<u64>,
    saved: Option<SavedIdentity>,
    next_request: u64,
}

impl Default for ProjectSession {
    fn default() -> Self {
        let now = OffsetDateTime::now_utc();
        Self {
            header: Project {
                schema_version: 1,
                id: Uuid::new_v4(),
                title: DEFAULT_TITLE.into(),
                created_utc: now,
                updated_utc: now,
                pages: Vec::new(),
            },
            name: DEFAULT_NAME.into(),
            path: None,
            directory: None,
            operation: Operation::Idle,
            name_draft: None,
            #[cfg(target_arch = "wasm32")]
            browser_name: None,
            saved: None,
            next_request: 0,
        }
    }
}

impl ProjectSession {
    pub(super) fn is_idle(&self) -> bool {
        matches!(self.operation, Operation::Idle)
    }

    pub(super) fn is_dirty(&self, pages: &Pages) -> bool {
        self.saved.as_ref().map_or_else(
            || {
                self.name != DEFAULT_NAME
                    || self.header.title != DEFAULT_TITLE
                    || pages.iter().any(|page| {
                        page.has_source() || !page.annotations.is_empty()
                    })
            },
            |(identity, title, name)| {
                *identity != pages.identity()
                    || *title != self.header.title
                    || *name != self.name
            },
        )
    }

    pub(super) fn request_id(&mut self) -> u64 {
        self.next_request += 1;
        self.next_request
    }
}

pub(super) fn validated_name(
    draft: &str,
) -> Result<(String, String), &'static str> {
    let draft = draft.trim();
    let stem = draft
        .rsplit_once('.')
        .filter(|(_, extension)| extension.eq_ignore_ascii_case("docscan"))
        .map_or(draft, |(stem, _)| stem)
        .trim();
    if stem.is_empty() {
        return Err("Enter a project name.");
    }
    if stem.chars().count() > 100 {
        return Err("Use at most 100 characters.");
    }
    if stem.ends_with('.')
        || stem.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                )
        })
    {
        return Err("Remove invalid filename characters or a trailing period.");
    }
    let reserved = stem.split('.').next().unwrap_or("").to_ascii_uppercase();
    if matches!(
        reserved.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        return Err("Choose another name; this one is reserved by Windows.");
    }
    Ok((stem.into(), format!("{stem}.docscan")))
}

pub(super) fn rename_update(
    state: &mut FastFill,
    message: &Message,
) -> Option<Task<Message>> {
    if let Message::RenameProject(viewport) = message {
        if !super::project_view::enabled(state)
            || state.page_editor.is_open()
            || state.show_shortcuts
            || state.palette.open
        {
            return Some(Task::none());
        }
        state.accept_text();
        state.cancel_interaction();
        state.open_menu = None;
        state.project.name_draft = Some(
            state
                .project
                .name
                .rsplit_once('.')
                .filter(|(_, extension)| {
                    extension.eq_ignore_ascii_case("docscan")
                })
                .map_or(state.project.name.as_str(), |(stem, _)| stem)
                .to_owned(),
        );
        #[cfg(target_arch = "wasm32")]
        if super::phone::active(*viewport) {
            return Some(super::web_text::open_project_name(state));
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = viewport;
        return Some(iced::widget::operation::focus(NAME_INPUT_ID));
    }
    state.project.name_draft.as_ref()?;
    match message {
        Message::ProjectNameChanged(value) => {
            if value.chars().count() <= 200 {
                state.project.name_draft = Some(value.clone());
            }
        }
        Message::ConfirmProjectName => {
            let name = validated_name(state.project.name_draft.as_deref()?);
            let _ = confirm_name(state, name);
        }
        Message::CancelProjectName
        | Message::CancelInteraction
        | Message::ModalBackdrop => {
            close_name(state);
        }
        Message::ModifiersChanged(modifiers) => state.modifiers = *modifiers,
        Message::FocusLost => {
            state.modifiers = super::DragModifiers::default();
        }
        Message::CloseRequested(_) => {
            close_name(state);
            return None;
        }
        Message::SmartSnap(super::snap::Event::Ready(..))
        | Message::PageEdit(super::page_edit::Event::Ready(..)) => {
            return None;
        }
        #[cfg(not(target_arch = "wasm32"))]
        Message::Recovery(_) => return None,
        _ => {}
    }
    Some(Task::none())
}

pub(super) fn confirm_name(
    state: &mut FastFill,
    name: Result<(String, String), &'static str>,
) -> Result<(), &'static str> {
    let (title, name) = name?;
    let mut header = state.project.header.clone();
    header.title.clone_from(&title);
    if let Err(error) = state.pages.check_header(&header) {
        state.status = error.into();
        state.status_is_error = true;
        return Err(error);
    }
    state.project.header.title = title;
    state.project.name = name;
    close_name(state);
    state.status = "Project renamed. Save to download a copy.".into();
    state.status_is_error = false;
    Ok(())
}

pub(super) fn close_name(state: &mut FastFill) {
    state.project.name_draft = None;
    #[cfg(target_arch = "wasm32")]
    if state.project.browser_name.take().is_some() {
        super::web_text::close();
    }
}

impl FastFill {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn open_startup_path(&mut self, path: PathBuf) -> Task<Message> {
        let id = self.project.request_id();
        self.project.operation = Operation::Opening(id);
        self.status = "Opening project…".into();
        self.status_is_error = false;
        Task::perform(
            async move {
                super::project_io::open_project_path(path)
                    .map(|opened| Some(Arc::new(opened)))
            },
            move |result| Message::ProjectOpened(id, result),
        )
    }

    pub(super) fn project_snapshot(&self) -> Result<SaveSnapshot, String> {
        let mut project = self.project.header.clone();
        project.updated_utc = OffsetDateTime::now_utc();
        project.pages = self
            .pages
            .iter()
            .map(|page| {
                encode_editor_page(&page.metadata, &page.annotations)
                    .map_err(|error| error.to_string())
            })
            .collect::<Result<Vec<_>, String>>()?;
        if project.pages.iter().any(|page| page.brightness != 0) {
            project.schema_version = project.schema_version.max(2);
        }
        if !self.pages.pdf_sources.is_empty() {
            project.schema_version = project.schema_version.max(3);
        }
        Ok(SaveSnapshot {
            project,
            pdf_sources: self.pages.pdf_sources.clone(),
            images: self
                .pages
                .iter()
                .map(|page| {
                    if page.metadata.source_pdf.is_some() {
                        None
                    } else {
                        page.image.as_ref().map(|image| image.handle.clone())
                    }
                })
                .collect(),
        })
    }

    fn request_leave(&mut self, action: LeaveAction) -> Task<Message> {
        self.accept_text();
        self.cancel_interaction();
        if self.project.is_dirty(&self.pages) {
            self.project.operation = Operation::Confirm(action);
            Task::none()
        } else {
            self.leave_project(action)
        }
    }

    fn leave_project(&mut self, action: LeaveAction) -> Task<Message> {
        match action {
            LeaveAction::New => {
                let directory = self.project.directory.clone();
                // Preserve request numbering across document replacements.
                let next_request = self.project.next_request;
                self.project = ProjectSession {
                    directory,
                    next_request,
                    ..ProjectSession::default()
                };
                self.pages = Pages::default();
                self.navigation.fit();
                self.page_scroll = 0.0;
                self.cancel_interaction();
                self.status = "New project.".into();
                self.status_is_error = false;
                Task::none()
            }
            LeaveAction::Open => {
                let id = self.project.request_id();
                self.project.operation = Operation::Opening(id);
                self.status = "Opening project…".into();
                self.status_is_error = false;
                Task::perform(
                    super::project_io::open_project(
                        self.project.directory.clone(),
                    ),
                    move |result| Message::ProjectOpened(id, result),
                )
            }
            LeaveAction::Close(id) => {
                #[cfg(not(target_arch = "wasm32"))]
                return super::recovery::close(self, id);
                #[cfg(target_arch = "wasm32")]
                iced::window::close(id)
            }
        }
    }

    fn save_project(
        &mut self,
        save_as: bool,
        leave: Option<LeaveAction>,
    ) -> Task<Message> {
        self.accept_text();
        self.cancel_interaction();
        self.project.operation = Operation::Idle;
        let snapshot = match self.project_snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.status = error;
                self.status_is_error = true;
                return Task::none();
            }
        };
        let id = self.project.request_id();
        self.project.operation = Operation::Saving {
            id,
            identity: self.pages.identity(),
            leave,
            updated: snapshot.project.updated_utc,
        };
        self.status = "Saving project…".into();
        self.status_is_error = false;
        let path = if save_as {
            None
        } else {
            self.project.path.clone()
        };
        Task::perform(
            super::project_io::save_project(
                snapshot,
                path,
                self.project.directory.clone(),
                self.project.name.clone(),
            ),
            move |result| Message::ProjectSaved(id, result),
        )
    }

    fn project_opened(
        &mut self,
        id: u64,
        result: &Result<Option<Arc<OpenedProject>>, String>,
    ) {
        let Operation::Opening(active) = self.project.operation else {
            return;
        };
        if active != id {
            return;
        }
        self.project.operation = Operation::Idle;
        match result {
            Ok(Some(opened)) => match Pages::from_opened(opened) {
                Ok(pages) => {
                    let mut header = opened.project.clone();
                    header.pages.clear();
                    self.project.header = header;
                    self.project.path.clone_from(&opened.path);
                    self.project.name.clone_from(&opened.name);
                    if let Some(directory) =
                        opened.path.as_ref().and_then(|path| path.parent())
                    {
                        self.project.directory = Some(directory.to_path_buf());
                        self.image_directory = Some(directory.to_path_buf());
                    }
                    self.project.saved = Some((
                        pages.identity(),
                        self.project.header.title.clone(),
                        opened.name.clone(),
                    ));
                    self.pages = pages;
                    self.navigation.fit();
                    self.page_scroll = 0.0;
                    self.cancel_interaction();
                    self.status = format!(
                        "Opened {} ({} pages).",
                        self.project.name,
                        self.pages.len()
                    );
                    self.status_is_error = false;
                }
                Err(error) => {
                    self.status = error;
                    self.status_is_error = true;
                }
            },
            Ok(None) => {
                self.status = "Open canceled; current project kept.".into();
                self.status_is_error = false;
            }
            Err(error) => {
                self.status.clone_from(error);
                self.status_is_error = true;
            }
        }
    }

    fn project_saved(
        &mut self,
        id: u64,
        result: &Result<Option<SaveReceipt>, String>,
    ) -> Task<Message> {
        let Operation::Saving { id: active, .. } = self.project.operation
        else {
            return Task::none();
        };
        if active != id {
            return Task::none();
        }
        let Operation::Saving {
            identity,
            leave,
            updated,
            ..
        } = std::mem::take(&mut self.project.operation)
        else {
            unreachable!()
        };
        match result {
            Ok(Some(receipt)) => {
                self.project.path.clone_from(&receipt.path);
                self.project.name.clone_from(&receipt.name);
                self.project.saved = Some((
                    identity,
                    self.project.header.title.clone(),
                    receipt.name.clone(),
                ));
                self.project.header.updated_utc = updated;
                if let Some(directory) =
                    receipt.path.as_ref().and_then(|path| path.parent())
                {
                    self.project.directory = Some(directory.to_path_buf());
                }
                self.status = format!("Saved {}.", receipt.name);
                self.status_is_error = false;
                if let Some(action) = leave {
                    return self.leave_project(action);
                }
            }
            Ok(None) => {
                self.status = "Save canceled; current project kept.".into();
                self.status_is_error = false;
            }
            Err(error) => {
                self.status.clone_from(error);
                self.status_is_error = true;
            }
        }
        Task::none()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn restore_project(
        &mut self,
        opened: &OpenedProject,
    ) -> Result<(), String> {
        let pages = Pages::from_opened(opened)?;
        let mut header = opened.project.clone();
        header.pages.clear();
        self.project.header = header;
        self.project.path = None;
        self.project.name.clone_from(&opened.name);
        self.project.saved = None;
        self.project.operation = Operation::Idle;
        self.pages = pages;
        self.navigation.fit();
        self.page_scroll = 0.0;
        self.cancel_interaction();
        self.status =
            "Recovered unsaved work. Save to keep a project copy.".into();
        self.status_is_error = false;
        Ok(())
    }
}

pub(super) fn update(
    state: &mut FastFill,
    message: &Message,
) -> Option<Task<Message>> {
    match message {
        Message::ProjectOpened(id, result) => {
            state.project_opened(*id, result);
            return Some(Task::none());
        }
        Message::ProjectSaved(id, result) => {
            return Some(state.project_saved(*id, result));
        }
        _ => {}
    }
    if !state.project.is_idle() {
        if let Operation::Confirm(action) = state.project.operation {
            match message {
                Message::DiscardProject => {
                    state.project.operation = Operation::Idle;
                    return Some(state.leave_project(action));
                }
                Message::SaveBeforeLeave => {
                    return Some(state.save_project(false, Some(action)));
                }
                Message::KeepProject | Message::CancelInteraction => {
                    state.project.operation = Operation::Idle;
                }
                _ => {}
            }
        }
        if matches!(message, Message::FocusLost) {
            state.cancel_interaction();
            state.modifiers = super::DragModifiers::default();
        }
        if let Message::ModifiersChanged(modifiers) = message {
            // A command-key release during I/O must not leave Ctrl stuck.
            state.modifiers = *modifiers;
        }
        return Some(Task::none());
    }
    let action = match message {
        Message::NewProject => Some(LeaveAction::New),
        Message::OpenProject => Some(LeaveAction::Open),
        Message::CloseRequested(id) => Some(LeaveAction::Close(*id)),
        Message::SaveProject | Message::SaveProjectAs => None,
        Message::KeepProject
        | Message::DiscardProject
        | Message::SaveBeforeLeave => return Some(Task::none()),
        _ => return None,
    };
    if state.image_picker != ImagePicker::Idle
        || state.confirm_delete_all
        || state.confirm_delete_page
        || state.dragged_page.is_some()
    {
        return Some(Task::none());
    }
    Some(if let Some(action) = action {
        state.request_leave(action)
    } else {
        state.save_project(matches!(message, Message::SaveProjectAs), None)
    })
}

#[cfg(test)]
mod tests;
