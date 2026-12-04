#[cfg(all(feature = "native-camera", not(target_arch = "wasm32")))]
mod camera;
mod command;
mod confirmation;
mod controller;
mod export;
mod export_io;
mod help;
#[cfg(test)]
mod interaction_tests;
mod menu;
mod notice;
mod page_edit;
mod pages;
mod palette;
mod pdf;
mod pdf_preview;
mod phone;
mod project;
mod project_io;
mod project_view;
mod rail;
#[cfg(not(target_arch = "wasm32"))]
mod recovery;
mod snap;
mod spinner;
mod stroke_controls;
mod text;
mod text_controls;
mod toolbar;
mod touch_cursor;
mod view;
#[cfg(target_arch = "wasm32")]
mod web_camera;
#[cfg(target_arch = "wasm32")]
mod web_clipboard;
#[cfg(target_arch = "wasm32")]
mod web_text;

#[cfg(test)]
use crate::page_canvas::CanvasState;
#[cfg(test)]
use crate::page_canvas::{PageCanvas, page_viewport};
use crate::picker::ImportedImage;
use controller::{shortcut_message, update};
#[cfg(test)]
use fastfill::annotations::ResizeCorner;
use fastfill::annotations::{
    AnnotationColor, Annotations, DragModifiers, Pointer, TextFormat,
    TextTypeface, Tool,
};
use fastfill::geometry::{Navigation, Point as PagePoint};
use fastfill::geometry::{Rect as PageRect, Size as PageSize};
use fastfill::interaction::GestureDelta;
use iced::keyboard;
#[cfg(test)]
use iced::widget::canvas;
#[cfg(test)]
use iced::widget::image::Handle;
use iced::widget::text_editor;
#[cfg(test)]
use iced::{Point, Rectangle, Renderer, Theme};
#[cfg(test)]
use iced::{mouse, touch};
use pages::Pages;
use project::ProjectSession;
use rail::PageDrag;
#[cfg(test)]
use view::document;
use view::view;

const DEFAULT_PAGE: PageSize = PageSize::new(612.0, 612.0 * 1_123.0 / 794.0);
const TEXT_EDITOR_ID: &str = "inline-text-editor";

#[derive(Default)]
// Independent UI flags; document/workflow state stays with its owners.
#[allow(clippy::struct_excessive_bools)]
struct FastFill {
    pages: Pages,
    pdf_preview: pdf_preview::PreviewQueue,
    project: ProjectSession,
    navigation: Navigation,
    theme_override: Option<iced::Theme>,
    modifiers: DragModifiers,
    input_epoch: u64,
    image_picker: ImagePicker,
    status: String,
    status_is_error: bool,
    notice: Option<notice::Notice>,
    confirm_delete_all: bool,
    confirm_delete_page: bool,
    show_shortcuts: bool,
    palette: palette::Palette,
    open_menu: Option<menu::Kind>,
    phone: phone::Phone,
    dragged_page: Option<PageDrag>,
    // Shared by the clipped rail and its floating layer; not document state.
    rail_motion: std::cell::RefCell<rail::Motion>,
    page_scroll: f32,
    image_directory: Option<std::path::PathBuf>,
    export_directory: Option<std::path::PathBuf>,
    text_content: text_editor::Content,
    font_size_input: Option<String>,
    stroke_width_input: Option<String>,
    page_editor: page_edit::PageEditor,
    smart_snap: snap::SmartSnap,
    #[cfg(all(feature = "native-camera", not(target_arch = "wasm32")))]
    camera: camera::CameraScreen,
    #[cfg(target_arch = "wasm32")]
    browser_camera: Option<u64>,
    browser_text: Option<u64>,
    #[cfg(not(target_arch = "wasm32"))]
    recovery: recovery::Recovery,
    #[cfg(not(target_arch = "wasm32"))]
    startup_path: Option<std::path::PathBuf>,
}

impl FastFill {
    #[cfg(test)]
    fn image(&self) -> Option<&ImportedImage> {
        self.pages.current().image()
    }

    fn annotations(&self) -> &Annotations {
        &self.pages.current().annotations
    }

    fn annotations_mut(&mut self) -> &mut Annotations {
        &mut self.pages.current_mut().annotations
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickPurpose {
    Add,
    Replace,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ImagePicker {
    #[default]
    Idle,
    ConfirmReplace,
    Picking(PickPurpose),
}

#[derive(Clone, Debug)]
pub(crate) enum Message {
    #[cfg(target_arch = "wasm32")]
    BrowserClipboard(web_clipboard::Event),
    #[cfg(target_arch = "wasm32")]
    BrowserText(u64, web_text::Event),
    SystemThemeChanged(iced::theme::Mode),
    DismissNotice,
    NoticeTick(iced::time::Instant),
    #[cfg(all(feature = "native-camera", not(target_arch = "wasm32")))]
    Camera(camera::Event),
    #[cfg(target_arch = "wasm32")]
    BrowserCamera(web_camera::Event),
    PageEdit(page_edit::Event),
    SmartSnap(snap::Event),
    ViewportResized,
    #[cfg(target_arch = "wasm32")]
    BrowserResized(iced::Size),
    #[cfg(not(target_arch = "wasm32"))]
    Recovery(recovery::Event),
    #[cfg(not(target_arch = "wasm32"))]
    RestoreRecovery,
    #[cfg(not(target_arch = "wasm32"))]
    DiscardRecovery,
    #[cfg(not(target_arch = "wasm32"))]
    DeferRecovery,
    NewProject,
    OpenProject,
    SaveProject,
    SaveProjectAs,
    RenameProject(iced::Size),
    ProjectNameChanged(String),
    ConfirmProjectName,
    CancelProjectName,
    ExportPdf,
    ExportPdfLossless,
    ContinuePdfExport,
    CancelPdfExport,
    PdfExportProgress(u64, usize, usize, fastfill::pdf_import::PdfStage),
    PdfExported(u64, Result<Option<export_io::ExportReceipt>, String>),
    DiscardProject,
    SaveBeforeLeave,
    KeepProject,
    CloseRequested(iced::window::Id),
    ProjectOpened(
        u64,
        Result<Option<std::sync::Arc<project_io::OpenedProject>>, String>,
    ),
    ProjectSaved(u64, Result<Option<project_io::SaveReceipt>, String>),
    AddPage,
    AskReplacePage,
    ConfirmReplacePage,
    KeepPage,
    ImagePicked(PickPurpose, Result<Option<ImportedImage>, String>),
    ImportPdf,
    CancelPdfImport,
    PdfProgress(u64, usize, usize),
    PdfStage(u64, usize, usize, fastfill::pdf_import::PdfStage),
    PdfImported(u64, Result<Option<std::sync::Arc<pdf::PdfBatch>>, String>),
    PdfPreviewReady(u64, Result<pdf_preview::Ready, String>),
    SelectPage(usize),
    MovePageLeft,
    MovePageRight,
    PageRail(rail::Event),
    AskDeletePage,
    ConfirmDeletePage,
    SetTool(Tool),
    KeyboardShortcut(Box<Message>),
    SelectAll,
    Undo,
    Redo,
    ResetRotation,
    DeleteSelected,
    AskDeleteAll,
    ConfirmDeleteAll,
    KeepAll,
    ModalBackdrop,
    ToggleMenu(menu::Kind),
    CloseMenu,
    MenuAction(Box<Message>),
    Phone(phone::Event),
    ShowShortcuts,
    HideShortcuts,
    Palette(palette::Event),
    SendToBack,
    BringToFront,
    SetColor(AnnotationColor),
    SetTextTypeface(TextTypeface),
    SetTextSize(f32),
    FontSize(text_controls::Event),
    StrokeWidth(stroke_controls::Event),
    ToggleTextBold,
    ToggleTextItalic,
    ToggleTextUnderline,
    ToggleFill,
    TextAction(text_editor::Action),
    AcceptText,
    DrawPressed(Pointer, PagePoint, f32),
    DrawMoved(Pointer, PagePoint, bool),
    DrawReleased(Pointer, PagePoint, bool),
    ModifiersChanged(DragModifiers),
    CancelInteraction,
    FocusLost,
    Fit,
    OneToOne(PageRect),
    Pan(PagePoint),
    ZoomAt {
        factor: f32,
        anchor: PagePoint,
        viewport: PageRect,
    },
    TouchGesture {
        delta: GestureDelta,
        viewport: PageRect,
    },
}

pub(crate) fn run(startup_path: Option<std::path::PathBuf>) -> iced::Result {
    // Set aliases before layout requests bold/italic UI fonts in the browser.
    crate::appearance::initialize_fonts();
    let window = iced::window::Settings {
        maximized: true,
        #[cfg(target_os = "linux")]
        platform_specific: iced::window::settings::PlatformSpecific {
            application_id: "fastfill".into(),
            ..Default::default()
        },
        ..iced::window::Settings::default()
    };
    #[cfg(target_os = "windows")]
    let window = iced::window::Settings {
        icon: Some(window_icon()),
        ..window
    };
    iced::application(move || boot(startup_path.clone()), update, view)
        .window(window)
        .title(|state: &FastFill| {
            #[cfg(target_arch = "wasm32")]
            {
                let name = std::path::Path::new(&state.project.name)
                    .file_stem()
                    .and_then(std::ffi::OsStr::to_str)
                    .unwrap_or(&state.project.name);
                let title = format!("FastFill – {name}");
                let show_link = project_view::enabled(state)
                    && !state.page_editor.is_open()
                    && !state.phone.is_open()
                    && state.open_menu.is_none()
                    && !state.show_shortcuts
                    && !state.palette.open;
                sync_browser_chrome(&title, show_link);
                title
            }
            #[cfg(not(target_arch = "wasm32"))]
            format!(
                "FastFill — {}{}",
                state.project.name,
                if state.project.is_dirty(&state.pages) {
                    " *"
                } else {
                    ""
                }
            )
        })
        .window_size((1_200.0, 800.0))
        .antialiasing(true)
        .theme(|state: &FastFill| state.theme_override.clone())
        .exit_on_close_request(false)
        .subscription(|state| {
            let mut subscriptions = vec![
                iced::system::theme_changes().map(Message::SystemThemeChanged),
                if state.palette.open {
                    iced::event::listen_with(palette_event)
                } else {
                    iced::event::listen_with(normal_event)
                },
            ];
            if state.notice.is_some() {
                subscriptions
                    .push(iced::window::frames().map(Message::NoticeTick));
            }
            #[cfg(not(target_arch = "wasm32"))]
            if std::env::var_os("FASTFILL_TOUCH_LOG").is_some() {
                subscriptions.push(iced::event::listen_with(
                    |event, status, _| {
                        touch_cursor::trace_input(
                            &event,
                            "global",
                            format_args!("status={status:?}"),
                        );
                        None::<Message>
                    },
                ));
            }
            if state.page_editor.is_open() {
                subscriptions.push(iced::event::listen_with(|event, _, _| {
                    match event {
                        iced::Event::Mouse(
                            iced::mouse::Event::ButtonReleased(
                                iced::mouse::Button::Left,
                            ),
                        )
                        | iced::Event::Touch(
                            iced::touch::Event::FingerLifted { .. }
                            | iced::touch::Event::FingerLost { .. },
                        ) => Some(Message::PageEdit(page_edit::Event::View(
                            page_edit::viewer::Event::Compare(false),
                        ))),
                        _ => None,
                    }
                }));
            }
            iced::Subscription::batch(subscriptions)
        })
        .run()
}

// Winit's web window title sets the canvas alt text only. Keep the title and
// link in the DOM in sync with the editor.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(inline_js = "
export function sync_browser_chrome(title, showLink) {
    if (document.title !== title) document.title = title;
    const link = document.getElementById('fastfill-source');
    if (link && link.hidden === showLink) link.hidden = !showLink;
}
")]
extern "C" {
    fn sync_browser_chrome(title: &str, show_link: bool);
}

#[cfg(target_os = "windows")]
fn window_icon() -> iced::window::Icon {
    let pixels = image::load_from_memory_with_format(
        include_bytes!("../../assets/AppIcon.png"),
        image::ImageFormat::Png,
    )
    .expect("Bundled app icon must be a valid PNG")
    .into_rgba8();
    let (width, height) = pixels.dimensions();
    iced::window::icon::from_rgba(pixels.into_raw(), width, height)
        .expect("Bundled app icon must have valid dimensions")
}

#[cfg(all(test, target_os = "windows"))]
#[test]
fn bundled_windows_icon_decodes() {
    let (_, size) = window_icon().into_raw();
    assert_eq!((size.width, size.height), (150, 150));
}

#[cfg(test)]
#[test]
fn bundled_icon_has_a_transparent_margin() {
    let icon = image::load_from_memory_with_format(
        include_bytes!("../../assets/AppIcon.png"),
        image::ImageFormat::Png,
    )
    .unwrap()
    .into_rgba8();
    assert_eq!(icon.dimensions(), (150, 150));
    assert_eq!(icon.get_pixel(0, 0)[3], 0);
    assert_eq!(icon.get_pixel(75, 75)[3], 255);
}

fn normal_event(
    event: iced::Event,
    status: iced::event::Status,
    id: iced::window::Id,
) -> Option<Message> {
    app_event(event, status, id, false)
}

fn palette_event(
    event: iced::Event,
    status: iced::event::Status,
    id: iced::window::Id,
) -> Option<Message> {
    app_event(event, status, id, true)
}

fn app_event(
    event: iced::Event,
    status: iced::event::Status,
    id: iced::window::Id,
    palette_open: bool,
) -> Option<Message> {
    match event {
        iced::Event::Window(iced::window::Event::CloseRequested) => {
            Some(Message::CloseRequested(id))
        }
        iced::Event::Window(iced::window::Event::Unfocused) => {
            Some(Message::FocusLost)
        }
        iced::Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
            Some(Message::ModifiersChanged(DragModifiers {
                square: m.control(),
                force_move: m.shift(),
                force_resize: m.alt(),
            }))
        }
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key,
            modifiers,
            ..
        }) => {
            if palette_open {
                palette::shortcut(key, modifiers)
            } else {
                shortcut_message(key, modifiers, status)
                    .map(|message| Message::KeyboardShortcut(Box::new(message)))
            }
        }
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            #[cfg(target_arch = "wasm32")]
            return Some(Message::BrowserResized(size));
            #[cfg(not(target_arch = "wasm32"))]
            {
                let _ = size;
                Some(Message::ViewportResized)
            }
        }
        _ => None,
    }
}

#[cfg_attr(
    target_arch = "wasm32",
    expect(
        clippy::needless_pass_by_value,
        reason = "Native startup owns the path"
    )
)]
fn boot(
    startup_path: Option<std::path::PathBuf>,
) -> (FastFill, iced::Task<Message>) {
    let state = FastFill::default();
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut state = state;
        state.startup_path = startup_path;
        state.project.operation = project::Operation::Recovering;
        (state, recovery::start())
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = startup_path;
        (state, iced::Task::none())
    }
}

fn page_size(state: &FastFill) -> PageSize {
    state.pages.current().size
}

#[cfg(test)]
mod tests;
