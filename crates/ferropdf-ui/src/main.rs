//! FerroPDF v1.3.0 desktop application built on Iced 0.14 (`wgpu` + `tiny-skia` fallback).
//!
//! Designed with a document-first layout and a zero-flash layered page stack:
//! immutable base page raster (Layer 0) + transparent ink/text-snapped highlight overlay (Layer 1)
//! + crisp vector notes, text additions, and Apple-Preview-style interactive form fields (Layer 2).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod default_pdf;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use ferropdf_core::command::{
    AddAnnotationCommand, ClearPageAnnotationsCommand, RemoveAnnotationCommand, RotateViewCommand,
};
use ferropdf_core::{
    AnnotationColor, AnnotationKind, CommandHistory, DetectedFormField, DocumentSession,
    EditableTextBlock, FormFieldKind, NormalizedPoint, NormalizedRect, PageAnnotation, PageCache,
    PageDimension, RenderedBitmap, UserPreferences, ViewMode, render_annotations_overlay,
    snap_highlight_to_text,
};
use ferropdf_render::{ExportImageFormat, PageStructureInfo, PdfiumBackend};
use ferropdf_struct::{
    EncryptionAlgorithm, EncryptionOptions, OptimizeOptions, PdfPermissions, SanitizeOptions,
    apply_annotations_to_pdf_with_password, apply_redactions_to_pdf, create_sample_pdf,
    decrypt_pdf, embed_ocr_text_layer, encrypt_pdf, extract_pages, images_to_pdf, inspect_pdf,
    merge_pdfs, optimize_pdf, rotate_pages, sanitize_pdf,
};
use iced::widget::{
    button, column, container, image, mouse_area, pin, row, scrollable, space, stack, text,
    text_input,
};
use iced::{
    Alignment, Background, Border, Color, Element, Length, Shadow, Size, Task, Theme, Vector,
    window,
};

/// Maximum number of pages rendered simultaneously in continuous scroll mode
/// to keep responsiveness instantaneous on large documents.
const MAX_CONTINUOUS_RENDER_PAGES: usize = 25;

/// Pixel budget for the transparent annotation overlay so every frame stays below
/// `iced_wgpu::image::cache::MAX_SYNC_SIZE` (2 MiB) and uploads synchronously at 60 FPS.
const MAX_OVERLAY_PIXELS: f32 = 420_000.0;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn main() -> iced::Result {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    iced::application(FerroPdfApp::new, FerroPdfApp::update, FerroPdfApp::view)
        .title(FerroPdfApp::title)
        .theme(FerroPdfApp::theme)
        .subscription(FerroPdfApp::subscription)
        .window(window::Settings {
            size: Size::new(1320.0, 880.0),
            icon: build_window_icon(),
            ..Default::default()
        })
        .centered()
        .run()
}

/// Interactive tool mode for the PDF viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ActiveTool {
    #[default]
    PanSelect,
    Highlight,
    Ink,
    StickyNote,
    TextBox,
    EditText,
    Redact,
}

impl ActiveTool {
    const fn hint(self) -> &'static str {
        match self {
            Self::PanSelect => "Modalità lettura e compilazione moduli.",
            Self::Highlight => {
                "Evidenziatore intelligente: trascina sul testo per evidenziare riga per riga."
            }
            Self::Ink => "Penna a mano libera: tieni premuto e disegna direttamente sulla pagina.",
            Self::StickyNote => {
                "Nota adesiva: clicca sulla pagina per inserire una nota e scrivi direttamente dentro."
            }
            Self::TextBox => {
                "Aggiungi testo: clicca sulla pagina e inizia a scrivere direttamente nel riquadro."
            }
            Self::EditText => {
                "Modifica testo (M4): clicca su un blocco di testo del PDF per modificarlo inline."
            }
            Self::Redact => {
                "Redazione irreversibile (M4): trascina sull'area da oscurare, poi premi 'Applica Redazione'."
            }
        }
    }
}

/// Tracks an active drag gesture on an annotation card, image, or fillable form field.
#[derive(Debug, Clone)]
enum WidgetDragTarget {
    MoveFormField {
        field_id: String,
        offset_x: f32,
        offset_y: f32,
    },
    ResizeFormField {
        field_id: String,
    },
    MoveAnnotation {
        ann_id: u64,
        offset_x: f32,
        offset_y: f32,
    },
    ResizeAnnotation {
        ann_id: u64,
    },
}

#[derive(Debug, Clone)]
struct WidgetDrag {
    page_index: usize,
    target: WidgetDragTarget,
}

/// Tracks an in-progress drawing or highlight drag on a specific page.
#[derive(Debug, Clone)]
struct ActiveDrag {
    page_index: usize,
    start: NormalizedPoint,
    current: NormalizedPoint,
    points: Vec<NormalizedPoint>,
}

struct RenderedPageItem {
    page_index: usize,
    rotation_deg: u16,
    base_bitmap: RenderedBitmap,
    /// Immutable base handle per zoom/rotation — never replaced during drawing or highlighting.
    base_handle: image::Handle,
    /// Lightweight transparent overlay for ink strokes and text-snapped highlights.
    overlay_handle: image::Handle,
    display_width: f32,
    display_height: f32,
}

struct FerroPdfApp {
    backend: Option<PdfiumBackend>,
    session: Option<DocumentSession>,
    history: CommandHistory,
    rendered_pages: Vec<RenderedPageItem>,
    page_structures: HashMap<usize, PageStructureInfo>,
    thumbnails: Vec<(usize, image::Handle)>,
    status_message: String,
    show_pages_sidebar: bool,
    show_inspector: bool,
    show_search_bar: bool,
    show_annot_bar: bool,
    show_tools_bar: bool,
    show_encrypt_bar: bool,
    show_forms: bool,
    active_tool: ActiveTool,
    active_color: AnnotationColor,
    text_font_size: f32,
    last_cursor_norm: Option<(usize, NormalizedPoint)>,
    active_drag: Option<ActiveDrag>,
    active_widget_drag: Option<WidgetDrag>,
    next_annotation_id: u64,
    image_annot_handles: HashMap<u64, image::Handle>,
    pending_encrypted_path: Option<PathBuf>,
    unlock_password_input: String,
    encrypt_user_pw: String,
    encrypt_owner_pw: String,
    encrypt_allow_print: bool,
    encrypt_allow_copy: bool,
    encrypt_allow_modify: bool,
    ocr_running: bool,
    ctrl_pressed: bool,
    search_query: String,
    search_page_rects: HashMap<usize, Vec<Vec<NormalizedRect>>>,
    search_occurrences: Vec<(usize, usize)>,
    active_match_idx: usize,
    next_doc_id: u64,
    preferences: UserPreferences,
    is_default_pdf_app: bool,
}

#[derive(Debug, Clone)]
enum Message {
    OpenFileDialog,
    CreateAndOpenSample,
    FileSelected(Option<PathBuf>),
    SetDefaultPdfApp,
    RefreshDefaultPdfStatus,
    PrevPage,
    NextPage,
    SelectPage(usize),
    CycleViewMode,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ModifiersChanged(iced::keyboard::Modifiers),
    WindowUnfocused,
    CtrlWheelZoom(iced::mouse::ScrollDelta),
    RotateLeft,
    RotateRight,
    Undo,
    Redo,
    TogglePagesSidebar,
    ToggleInspector,
    ToggleSearchBar,
    OpenSearchBar,
    CloseSearchBar,
    ToggleAnnotBar,
    ToggleToolsBar,
    ToggleEncryptBar,
    ToggleFormsMode,
    SelectTool(ActiveTool),
    SelectColor(AnnotationColor),
    FontSizeSmaller,
    FontSizeLarger,
    ClearPageAnnotations,
    AnnotationTextChanged(u64, String),
    RemoveSingleAnnotation(u64, usize),
    StartMoveAnnotation(usize, u64),
    StartResizeAnnotation(usize, u64),
    StartMoveFormField(usize, String),
    StartResizeFormField(usize, String),
    EndWidgetDrag,
    // M4: Image insertion, inline text block editing, irreversible redaction
    PickInsertImage,
    InsertImageSelected(Option<PathBuf>),
    StartEditTextBlock(usize, String),
    ApplyRedactionsDialog,
    ApplyRedactionsDestinationChosen(Option<PathBuf>),
    // M6: Encrypted PDF unlock, AES-256 encrypt/decrypt, sanitize, optimize, export/import, offline OCR
    UnlockPasswordChanged(String),
    SubmitUnlockPassword,
    CancelUnlockPassword,
    EncryptUserPwChanged(String),
    EncryptOwnerPwChanged(String),
    ToggleEncryptPrint,
    ToggleEncryptCopy,
    ToggleEncryptModify,
    SaveEncryptedPdfDialog,
    SaveEncryptedDestinationChosen(Option<PathBuf>),
    DecryptPdfDialog,
    DecryptDestinationChosen(Option<PathBuf>),
    SanitizePdfDialog,
    SanitizeDestinationChosen(Option<PathBuf>),
    OptimizePdfDialog,
    OptimizeDestinationChosen(Option<PathBuf>),
    ExportImagesDialog(ExportImageFormat),
    ExportImagesFolderChosen(ExportImageFormat, Option<PathBuf>),
    ExportTextDialog,
    ExportTextDestinationChosen(Option<PathBuf>),
    ImportImagesToPdfDialog,
    ImportImagesChosen(Option<(Vec<PathBuf>, PathBuf)>),
    RunOfflineOcrDialog,
    OcrDestinationChosen(Option<PathBuf>),
    OcrCompleted(Result<(PathBuf, usize, usize), String>),
    FormFieldChanged(String, String),
    FormCheckboxToggled(String),
    PageCursorMoved(usize, f32, f32),
    PageMouseDown(usize),
    PageMouseUp(usize),
    SaveAnnotatedPdf,
    SaveAnnotatedDestinationChosen(Option<PathBuf>),
    SearchQueryChanged(String),
    ExecuteSearch,
    NextSearchMatch,
    PrevSearchMatch,
    ExtractCurrentPage,
    ExtractDestinationChosen(Option<PathBuf>),
    MergeWithPdf,
    MergeFilesChosen(Option<(PathBuf, PathBuf)>),
    SaveRotatedPdf,
    SaveRotatedDestinationChosen(Option<PathBuf>),
}

impl FerroPdfApp {
    fn new() -> (Self, Task<Message>) {
        let preferences = UserPreferences::load_default();
        let is_default_pdf_app = default_pdf::is_default_pdf_reader();
        let cache = Arc::new(PageCache::new(256 * 1024 * 1024));
        let backend = PdfiumBackend::bind_default(cache).ok();
        let status_message = if backend.is_some() {
            format!("FerroPDF v{APP_VERSION} — Pronto. Apri un documento PDF.")
        } else {
            "PDFium non rilevato: posiziona pdfium.dll in assets/bin/.".to_owned()
        };

        let startup_task = std::env::args_os()
            .nth(1)
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .map(|p| Task::done(Message::FileSelected(Some(p))))
            .unwrap_or_else(Task::none);

        (
            Self {
                backend,
                session: None,
                history: CommandHistory::new(),
                rendered_pages: Vec::new(),
                page_structures: HashMap::new(),
                thumbnails: Vec::new(),
                status_message,
                show_pages_sidebar: preferences.show_pages_sidebar,
                show_inspector: preferences.show_inspector,
                show_search_bar: false,
                show_annot_bar: false,
                show_tools_bar: false,
                show_encrypt_bar: false,
                show_forms: true,
                active_tool: ActiveTool::PanSelect,
                active_color: AnnotationColor::Yellow,
                text_font_size: 14.0,
                last_cursor_norm: None,
                active_drag: None,
                active_widget_drag: None,
                next_annotation_id: 1,
                image_annot_handles: HashMap::new(),
                pending_encrypted_path: None,
                unlock_password_input: String::new(),
                encrypt_user_pw: String::new(),
                encrypt_owner_pw: String::new(),
                encrypt_allow_print: true,
                encrypt_allow_copy: true,
                encrypt_allow_modify: false,
                ocr_running: false,
                ctrl_pressed: false,
                search_query: String::new(),
                search_page_rects: HashMap::new(),
                search_occurrences: Vec::new(),
                active_match_idx: 0,
                next_doc_id: 1,
                preferences,
                is_default_pdf_app,
            },
            startup_task,
        )
    }

    fn title(&self) -> String {
        match &self.session {
            Some(s) => {
                let name = s
                    .path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Documento");
                let dirty_mark = if s.is_dirty { " *" } else { "" };
                format!("{name}{dirty_mark} — FerroPDF v{APP_VERSION}")
            }
            None => format!("FerroPDF v{APP_VERSION}"),
        }
    }

    fn theme(&self) -> Theme {
        Theme::Dark
    }

    fn subscription(&self) -> iced::Subscription<Message> {
        iced::event::listen_with(|event, _status, _window| match event {
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
                Some(Message::EndWidgetDrag)
            }
            iced::Event::Window(window::Event::Focused) => Some(Message::RefreshDefaultPdfStatus),
            iced::Event::Window(window::Event::Unfocused) => Some(Message::WindowUnfocused),
            iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(mods)) => {
                Some(Message::ModifiersChanged(mods))
            }
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key,
                modified_key,
                physical_key,
                modifiers,
                ..
            }) => {
                if modifiers.command() {
                    map_command_shortcut(&key, &modified_key, physical_key)
                } else if matches!(
                    key,
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape)
                ) {
                    Some(Message::CloseSearchBar)
                } else {
                    None
                }
            }
            _ => None,
        })
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::OpenFileDialog => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .add_filter("Documenti PDF", &["pdf"])
                            .pick_file()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::FileSelected,
                );
            }
            Message::CreateAndOpenSample => {
                let path = PathBuf::from("samples/minimal_sample.pdf");
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                match create_sample_pdf(&path, 5, "FerroPDF Demo") {
                    Ok(()) => self.load_document(path),
                    Err(err) => {
                        self.status_message = format!("Errore creazione sample PDF: {err}");
                    }
                }
            }
            Message::FileSelected(Some(path)) => {
                self.load_document(path);
            }
            Message::FileSelected(None) => {}
            Message::SetDefaultPdfApp => match default_pdf::register_and_open_default_apps() {
                Ok(true) => {
                    self.is_default_pdf_app = true;
                    self.status_message = "FerroPDF è già il lettore PDF predefinito.".to_owned();
                }
                Ok(false) => {
                    self.status_message =
                        "FerroPDF registrato: seleziona FerroPDF per i file .pdf nelle Impostazioni appena aperte."
                            .to_owned();
                }
                Err(err) => {
                    self.status_message = err;
                }
            },
            Message::RefreshDefaultPdfStatus => {
                if !self.is_default_pdf_app && default_pdf::is_default_pdf_reader() {
                    self.is_default_pdf_app = true;
                    self.status_message =
                        "FerroPDF impostato come lettore PDF predefinito!".to_owned();
                }
            }
            Message::PrevPage => {
                if let Some(session) = &mut self.session
                    && session.current_page > 0
                {
                    let prev = session.current_page - 1;
                    let _ = session.set_current_page(prev);
                    self.refresh_active_render();
                    return self.scroll_to_page_offset(prev, None);
                }
            }
            Message::NextPage => {
                if let Some(session) = &mut self.session
                    && session.current_page + 1 < session.page_count()
                {
                    let next = session.current_page + 1;
                    let _ = session.set_current_page(next);
                    self.refresh_active_render();
                    return self.scroll_to_page_offset(next, None);
                }
            }
            Message::SelectPage(idx) => {
                if let Some(session) = &mut self.session
                    && session.set_current_page(idx).is_ok()
                {
                    self.refresh_active_render();
                    return self.scroll_to_page_offset(idx, None);
                }
            }
            Message::CycleViewMode => {
                if let Some(session) = &mut self.session {
                    session.view_mode = match session.view_mode {
                        ViewMode::ContinuousScroll => ViewMode::TwoPage,
                        ViewMode::TwoPage => ViewMode::SinglePage,
                        ViewMode::SinglePage => ViewMode::ContinuousScroll,
                    };
                    self.preferences.view_mode = session.view_mode;
                    self.save_preferences();
                    self.refresh_active_render();
                }
            }
            Message::ZoomIn => {
                if let Some(session) = &mut self.session {
                    let next = (session.zoom * 1.2).min(DocumentSession::MAX_ZOOM);
                    let _ = session.set_zoom(next);
                    self.preferences.zoom = session.zoom;
                    self.save_preferences();
                    self.refresh_active_render();
                }
            }
            Message::ZoomOut => {
                if let Some(session) = &mut self.session {
                    let next = (session.zoom / 1.2).max(DocumentSession::MIN_ZOOM);
                    let _ = session.set_zoom(next);
                    self.preferences.zoom = session.zoom;
                    self.save_preferences();
                    self.refresh_active_render();
                }
            }
            Message::ZoomReset => {
                if let Some(session) = &mut self.session {
                    let _ = session.set_zoom(1.0);
                    self.preferences.zoom = session.zoom;
                    self.save_preferences();
                    self.refresh_active_render();
                }
            }
            Message::ModifiersChanged(mods) => {
                self.ctrl_pressed = mods.command();
            }
            Message::WindowUnfocused => {
                self.ctrl_pressed = false;
            }
            Message::CtrlWheelZoom(delta) => {
                if self.ctrl_pressed
                    && let Some(session) = &mut self.session
                {
                    let dy = match delta {
                        iced::mouse::ScrollDelta::Lines { y, .. } => y,
                        iced::mouse::ScrollDelta::Pixels { y, .. } => y / 30.0,
                    };
                    if dy.abs() > f32::EPSILON {
                        let factor = if dy > 0.0 { 1.12 } else { 1.0 / 1.12 };
                        let next = (session.zoom * factor)
                            .clamp(DocumentSession::MIN_ZOOM, DocumentSession::MAX_ZOOM);
                        let _ = session.set_zoom(next);
                        self.preferences.zoom = session.zoom;
                        self.save_preferences();
                        self.refresh_active_render();
                    }
                }
            }
            Message::RotateLeft => self.apply_rotate(-90),
            Message::RotateRight => self.apply_rotate(90),
            Message::Undo => {
                if let Some(session) = &mut self.session
                    && let Ok(true) = self.history.undo(session)
                {
                    self.status_message = "Operazione annullata.".to_owned();
                    self.rebuild_all_overlays();
                }
            }
            Message::Redo => {
                if let Some(session) = &mut self.session
                    && let Ok(true) = self.history.redo(session)
                {
                    self.status_message = "Operazione ripristinata.".to_owned();
                    self.rebuild_all_overlays();
                }
            }
            Message::TogglePagesSidebar => {
                self.show_pages_sidebar = !self.show_pages_sidebar;
                self.preferences.show_pages_sidebar = self.show_pages_sidebar;
                self.save_preferences();
                if self.show_pages_sidebar && self.thumbnails.is_empty() {
                    self.refresh_thumbnails();
                }
            }
            Message::ToggleInspector => {
                self.show_inspector = !self.show_inspector;
                self.preferences.show_inspector = self.show_inspector;
                self.save_preferences();
            }
            Message::ToggleSearchBar => {
                self.show_search_bar = !self.show_search_bar;
                if self.show_search_bar {
                    return iced::widget::operation::focus(search_input_id());
                }
                if !self.search_page_rects.is_empty() {
                    self.search_page_rects.clear();
                    self.search_occurrences.clear();
                    self.active_match_idx = 0;
                    self.rebuild_all_overlays();
                }
            }
            Message::OpenSearchBar => {
                if self.session.is_some() {
                    self.show_search_bar = true;
                    return iced::widget::operation::focus(search_input_id());
                }
            }
            Message::CloseSearchBar => {
                if self.show_search_bar {
                    self.show_search_bar = false;
                    if !self.search_page_rects.is_empty() {
                        self.search_page_rects.clear();
                        self.search_occurrences.clear();
                        self.active_match_idx = 0;
                        self.rebuild_all_overlays();
                    }
                }
            }
            Message::ToggleAnnotBar => {
                self.show_annot_bar = !self.show_annot_bar;
                if !self.show_annot_bar {
                    self.active_tool = ActiveTool::PanSelect;
                    self.active_drag = None;
                    self.active_widget_drag = None;
                } else if self.active_tool == ActiveTool::PanSelect {
                    self.active_tool = ActiveTool::Highlight;
                }
                self.status_message = self.active_tool.hint().to_owned();
            }
            Message::ToggleToolsBar => {
                self.show_tools_bar = !self.show_tools_bar;
                if !self.show_tools_bar {
                    self.show_encrypt_bar = false;
                }
            }
            Message::ToggleEncryptBar => {
                self.show_encrypt_bar = !self.show_encrypt_bar;
            }
            Message::ToggleFormsMode => {
                self.show_forms = !self.show_forms;
                if self.show_forms {
                    self.active_tool = ActiveTool::PanSelect;
                    self.active_drag = None;
                    let total_fields: usize = self
                        .rendered_pages
                        .iter()
                        .filter_map(|p| self.page_structures.get(&p.page_index))
                        .map(|s| s.form_fields.len())
                        .sum();
                    self.status_message = if total_fields > 0 {
                        format!(
                            "Rilevati {total_fields} campi modulo compilabili: clicca su una casella blu per scrivere."
                        )
                    } else {
                        "Nessun campo modulo rilevato nelle pagine visibili.".to_owned()
                    };
                } else {
                    self.status_message = "Modalità compilazione moduli chiusa.".to_owned();
                }
            }
            Message::SelectTool(tool) => {
                self.active_tool = tool;
                self.active_drag = None;
                self.active_widget_drag = None;
                match tool {
                    ActiveTool::Highlight | ActiveTool::StickyNote => {
                        if self.active_color == AnnotationColor::Black {
                            self.active_color = AnnotationColor::Yellow;
                        }
                    }
                    ActiveTool::Ink => {
                        if self.active_color == AnnotationColor::Yellow {
                            self.active_color = AnnotationColor::Red;
                        }
                    }
                    ActiveTool::TextBox | ActiveTool::EditText => {
                        self.active_color = AnnotationColor::Black;
                    }
                    ActiveTool::Redact | ActiveTool::PanSelect => {}
                }
                self.status_message = tool.hint().to_owned();
            }
            Message::SelectColor(color) => {
                self.active_color = color;
            }
            Message::FontSizeSmaller => {
                self.text_font_size = (self.text_font_size - 2.0).max(8.0);
            }
            Message::FontSizeLarger => {
                self.text_font_size = (self.text_font_size + 2.0).min(42.0);
            }
            Message::ClearPageAnnotations => {
                if let Some(session) = &mut self.session {
                    let page_idx = session.current_page;
                    if session.annotations_for_page(page_idx).is_empty() {
                        self.status_message =
                            format!("Nessuna annotazione presente a pagina {}.", page_idx + 1);
                    } else {
                        let cmd = Box::new(ClearPageAnnotationsCommand::new(page_idx));
                        if self.history.apply(cmd, session).is_ok() {
                            self.status_message =
                                format!("Annotazioni rimosse da pagina {}.", page_idx + 1);
                            self.rebuild_page_overlay(page_idx, None);
                        }
                    }
                }
            }
            Message::AnnotationTextChanged(ann_id, val) => {
                if let Some(session) = &mut self.session {
                    session.update_annotation_text(ann_id, val);
                }
            }
            Message::RemoveSingleAnnotation(ann_id, page_idx) => {
                if let Some(session) = &mut self.session {
                    let cmd = Box::new(RemoveAnnotationCommand::new(ann_id));
                    if self.history.apply(cmd, session).is_ok() {
                        self.status_message =
                            "Elemento rimosso (puoi ripristinarlo con ↶ Annulla).".to_owned();
                        self.rebuild_page_overlay(page_idx, None);
                    }
                }
            }
            Message::StartMoveAnnotation(page_index, ann_id) => {
                let rot = self
                    .session
                    .as_ref()
                    .and_then(|s| s.page_rotation(page_index))
                    .unwrap_or(0);
                let ann_pos = self
                    .session
                    .as_ref()
                    .and_then(|s| s.annotations.iter().find(|a| a.id == ann_id))
                    .and_then(|a| match a.kind {
                        AnnotationKind::StickyNote { pos, .. }
                        | AnnotationKind::TextBox { pos, .. } => Some(rotate_point(pos, rot)),
                        AnnotationKind::Image { rect, .. }
                        | AnnotationKind::TextReplace { rect, .. }
                        | AnnotationKind::Redaction { rect } => {
                            let vr = rotate_rect(rect, rot);
                            Some(NormalizedPoint::clamped(vr.x0, vr.y0))
                        }
                        AnnotationKind::Highlight { .. } | AnnotationKind::Ink { .. } => None,
                    });
                if let Some(vp_pos) = ann_pos {
                    let cursor = self
                        .last_cursor_norm
                        .filter(|(p, _)| *p == page_index)
                        .map(|(_, c)| c)
                        .unwrap_or(vp_pos);
                    self.active_drag = None;
                    self.active_widget_drag = Some(WidgetDrag {
                        page_index,
                        target: WidgetDragTarget::MoveAnnotation {
                            ann_id,
                            offset_x: (cursor.x - vp_pos.x).clamp(-0.25, 0.25),
                            offset_y: (cursor.y - vp_pos.y).clamp(-0.25, 0.25),
                        },
                    });
                }
            }
            Message::StartResizeAnnotation(page_index, ann_id) => {
                self.active_drag = None;
                self.active_widget_drag = Some(WidgetDrag {
                    page_index,
                    target: WidgetDragTarget::ResizeAnnotation { ann_id },
                });
            }
            Message::StartMoveFormField(page_index, field_id) => {
                let rot = self
                    .session
                    .as_ref()
                    .and_then(|s| s.page_rotation(page_index))
                    .unwrap_or(0);
                let field_vr = self
                    .page_structures
                    .get(&page_index)
                    .and_then(|s| s.form_fields.iter().find(|f| f.id == field_id))
                    .map(|f| rotate_rect(f.rect, rot));
                if let Some(vr) = field_vr {
                    let cursor = self
                        .last_cursor_norm
                        .filter(|(p, _)| *p == page_index)
                        .map(|(_, c)| c)
                        .unwrap_or(NormalizedPoint::clamped(vr.x0, vr.y0));
                    self.active_drag = None;
                    self.active_widget_drag = Some(WidgetDrag {
                        page_index,
                        target: WidgetDragTarget::MoveFormField {
                            field_id,
                            offset_x: (cursor.x - vr.x0).clamp(-0.15, vr.width() + 0.05),
                            offset_y: (cursor.y - vr.y0).clamp(-0.08, vr.height() + 0.05),
                        },
                    });
                }
            }
            Message::StartResizeFormField(page_index, field_id) => {
                self.active_drag = None;
                self.active_widget_drag = Some(WidgetDrag {
                    page_index,
                    target: WidgetDragTarget::ResizeFormField { field_id },
                });
            }
            Message::EndWidgetDrag => {
                if self.active_widget_drag.take().is_some() {
                    self.status_message = "Posizione elemento aggiornata.".to_owned();
                    self.rebuild_all_overlays();
                } else if let Some(drag) = self.active_drag.take() {
                    return self.commit_drag_annotation(drag);
                }
            }
            Message::PickInsertImage => {
                if self.session.is_none() {
                    return Task::none();
                }
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Inserisci Immagine nella Pagina Corrente (M4)")
                            .add_filter(
                                "Immagini",
                                &["png", "jpg", "jpeg", "tiff", "tif", "bmp", "webp"],
                            )
                            .pick_file()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::InsertImageSelected,
                );
            }
            Message::InsertImageSelected(Some(img_path)) => {
                if let Some(session) = &mut self.session {
                    match std::fs::read(&img_path) {
                        Ok(raw) => match ::image::load_from_memory(&raw) {
                            Ok(dyn_img) => {
                                let rgba_img = dyn_img.to_rgba8();
                                let (w, h) = rgba_img.dimensions();
                                let rgba_arc = Arc::new(rgba_img.into_raw());
                                let ext = img_path
                                    .extension()
                                    .and_then(|e| e.to_str())
                                    .unwrap_or("png")
                                    .to_ascii_lowercase();
                                let page_idx = session.current_page;
                                let page_dims =
                                    session
                                        .pages
                                        .get(page_idx)
                                        .copied()
                                        .unwrap_or(PageDimension {
                                            width_pt: 595.0,
                                            height_pt: 842.0,
                                        });
                                let box_w = 0.34_f32;
                                let img_aspect = (h as f32 / w.max(1) as f32).clamp(0.15, 3.5);
                                let page_aspect =
                                    (page_dims.width_pt / page_dims.height_pt.max(1.0)).max(0.3);
                                let box_h = (box_w * img_aspect * page_aspect).clamp(0.08, 0.55);
                                let rect =
                                    NormalizedRect::new(0.14, 0.14, 0.14 + box_w, 0.14 + box_h);

                                let id = self.next_annotation_id;
                                self.next_annotation_id += 1;
                                self.image_annot_handles.insert(
                                    id,
                                    image::Handle::from_rgba(w, h, rgba_arc.as_ref().clone()),
                                );

                                let ann = PageAnnotation {
                                    id,
                                    page_index: page_idx,
                                    kind: AnnotationKind::Image {
                                        rect,
                                        rgba: rgba_arc,
                                        width: w,
                                        height: h,
                                        raw_bytes: Arc::new(raw),
                                        format_ext: ext,
                                    },
                                };
                                let cmd = Box::new(AddAnnotationCommand { annotation: ann });
                                if self.history.apply(cmd, session).is_ok() {
                                    self.active_tool = ActiveTool::PanSelect;
                                    self.status_message = format!(
                                        "Immagine inserita a pagina {} (trascina ⋮⋮ per spostare o ↔ per ridimensionare).",
                                        page_idx + 1
                                    );
                                }
                            }
                            Err(err) => {
                                self.status_message = format!("Immagine non leggibile: {err}");
                            }
                        },
                        Err(err) => {
                            self.status_message = format!("Errore lettura immagine: {err}");
                        }
                    }
                }
            }
            Message::InsertImageSelected(None) => {}
            Message::StartEditTextBlock(page_idx, block_id) => {
                let maybe_block = self
                    .page_structures
                    .get(&page_idx)
                    .and_then(|s| s.text_blocks.iter().find(|b| b.id == block_id))
                    .cloned();
                if let (Some(block), Some(session)) = (maybe_block, &mut self.session) {
                    let id = self.next_annotation_id;
                    self.next_annotation_id += 1;
                    let ann = PageAnnotation {
                        id,
                        page_index: page_idx,
                        kind: AnnotationKind::TextReplace {
                            rect: block.rect,
                            original_text: block.text.clone(),
                            new_text: block.text,
                            font_size_pt: block.font_size_pt,
                            color: AnnotationColor::Black,
                        },
                    };
                    let cmd = Box::new(AddAnnotationCommand { annotation: ann });
                    if self.history.apply(cmd, session).is_ok() {
                        self.active_tool = ActiveTool::PanSelect;
                        self.status_message = format!(
                            "Blocco testo selezionato (pag. {}): modifica il testo e clicca 'Salva PDF'.",
                            page_idx + 1
                        );
                        self.rebuild_page_overlay(page_idx, None);
                        return iced::widget::operation::focus(annot_input_id(id));
                    }
                }
            }
            Message::ApplyRedactionsDialog => {
                let Some(session) = &self.session else {
                    return Task::none();
                };
                if !session.has_pending_redactions() {
                    self.status_message =
                        "Nessuna area di redazione marcata: usa lo strumento 'Oscura' prima."
                            .to_owned();
                    return Task::none();
                }
                let stem = session
                    .path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("documento");
                let suggested = format!("{stem}_oscurato.pdf");
                return Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_title("Applica Redazione Irreversibile e Salva PDF (M4)")
                            .set_file_name(suggested)
                            .add_filter("Documento PDF", &["pdf"])
                            .save_file()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::ApplyRedactionsDestinationChosen,
                );
            }
            Message::ApplyRedactionsDestinationChosen(Some(out_path)) => {
                if let Some(session) = &self.session {
                    let redactions = session.pending_redactions();
                    let src_path = session.path.clone();
                    let pw = session.password.clone();
                    match apply_redactions_to_pdf(
                        &src_path,
                        &out_path,
                        &redactions,
                        true,
                        pw.as_deref(),
                    ) {
                        Ok(summary) => {
                            self.load_document_with_password(out_path.clone(), None);
                            self.status_message = format!(
                                "Redazione irreversibile completata ({} aree, {} stream testo rimossi, {} immagini oscurate, metadati sanitizzati): {}",
                                summary.regions_redacted,
                                summary.text_ops_stripped,
                                summary.images_scrubbed,
                                out_path.display()
                            );
                        }
                        Err(err) => {
                            self.status_message = format!("Errore redazione PDF: {err}");
                        }
                    }
                }
            }
            Message::ApplyRedactionsDestinationChosen(None) => {}
            Message::UnlockPasswordChanged(pw) => {
                self.unlock_password_input = pw;
            }
            Message::SubmitUnlockPassword => {
                if let Some(path) = self.pending_encrypted_path.clone() {
                    let pw = self.unlock_password_input.clone();
                    self.load_document_with_password(path, Some(pw));
                }
            }
            Message::CancelUnlockPassword => {
                self.pending_encrypted_path = None;
                self.unlock_password_input.clear();
                self.status_message = "Apertura PDF cifrato annullata.".to_owned();
            }
            Message::EncryptUserPwChanged(pw) => {
                self.encrypt_user_pw = pw;
            }
            Message::EncryptOwnerPwChanged(pw) => {
                self.encrypt_owner_pw = pw;
            }
            Message::ToggleEncryptPrint => {
                self.encrypt_allow_print = !self.encrypt_allow_print;
            }
            Message::ToggleEncryptCopy => {
                self.encrypt_allow_copy = !self.encrypt_allow_copy;
            }
            Message::ToggleEncryptModify => {
                self.encrypt_allow_modify = !self.encrypt_allow_modify;
            }
            Message::SaveEncryptedPdfDialog => {
                let Some(session) = &self.session else {
                    return Task::none();
                };
                if self.encrypt_user_pw.is_empty() && self.encrypt_owner_pw.is_empty() {
                    self.status_message =
                        "Inserisci almeno una password di apertura o proprietario prima di cifrare."
                            .to_owned();
                    return Task::none();
                }
                let stem = session
                    .path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("documento");
                let suggested = format!("{stem}_cifrato.pdf");
                return Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_title("Salva PDF Cifrato AES-256 (M6)")
                            .set_file_name(suggested)
                            .add_filter("Documento PDF", &["pdf"])
                            .save_file()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::SaveEncryptedDestinationChosen,
                );
            }
            Message::SaveEncryptedDestinationChosen(Some(out_path)) => {
                if let Some(session) = &self.session {
                    let opts = EncryptionOptions {
                        user_password: self.encrypt_user_pw.clone(),
                        owner_password: self.encrypt_owner_pw.clone(),
                        algorithm: EncryptionAlgorithm::Aes256,
                        permissions: PdfPermissions {
                            allow_print: self.encrypt_allow_print,
                            allow_high_quality_print: self.encrypt_allow_print,
                            allow_copy: self.encrypt_allow_copy,
                            allow_modify: self.encrypt_allow_modify,
                            allow_annotations_and_forms: true,
                        },
                        encrypt_metadata: true,
                    };
                    match encrypt_pdf(&session.path, &out_path, &opts, session.password.as_deref())
                    {
                        Ok(()) => {
                            self.show_encrypt_bar = false;
                            self.encrypt_user_pw.clear();
                            self.encrypt_owner_pw.clear();
                            self.status_message =
                                format!("PDF cifrato con AES-256 salvato: {}", out_path.display());
                        }
                        Err(err) => {
                            self.status_message = format!("Errore cifratura AES-256: {err}");
                        }
                    }
                }
            }
            Message::SaveEncryptedDestinationChosen(None) => {}
            Message::DecryptPdfDialog => {
                let Some(session) = &self.session else {
                    return Task::none();
                };
                let stem = session
                    .path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("documento");
                let suggested = format!("{stem}_decifrato.pdf");
                return Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_title("Salva Copia Senza Password (M6)")
                            .set_file_name(suggested)
                            .add_filter("Documento PDF", &["pdf"])
                            .save_file()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::DecryptDestinationChosen,
                );
            }
            Message::DecryptDestinationChosen(Some(out_path)) => {
                if let Some(session) = &self.session {
                    let pw = session.password.as_deref().unwrap_or("");
                    match decrypt_pdf(&session.path, &out_path, pw) {
                        Ok(was_enc) => {
                            self.status_message = if was_enc {
                                format!("Password rimossa e PDF salvato: {}", out_path.display())
                            } else {
                                format!(
                                    "Il PDF non era cifrato; copia salvata in: {}",
                                    out_path.display()
                                )
                            };
                        }
                        Err(err) => {
                            self.status_message = format!("Errore rimozione password: {err}");
                        }
                    }
                }
            }
            Message::DecryptDestinationChosen(None) => {}
            Message::SanitizePdfDialog => {
                let Some(session) = &self.session else {
                    return Task::none();
                };
                let stem = session
                    .path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("documento");
                let suggested = format!("{stem}_sanitizzato.pdf");
                return Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_title("Salva PDF Sanitizzato senza Metadati/Script (M6)")
                            .set_file_name(suggested)
                            .add_filter("Documento PDF", &["pdf"])
                            .save_file()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::SanitizeDestinationChosen,
                );
            }
            Message::SanitizeDestinationChosen(Some(out_path)) => {
                if let Some(session) = &self.session {
                    match sanitize_pdf(
                        &session.path,
                        &out_path,
                        &SanitizeOptions::default(),
                        session.password.as_deref(),
                    ) {
                        Ok(s) => {
                            self.status_message = format!(
                                "PDF sanitizzato (Info rimossi: {}, XMP: {}, Script/Azioni: {}, Oggetti puliti: {}): {}",
                                s.info_removed,
                                s.xmp_streams_removed,
                                s.scripts_or_actions_removed,
                                s.objects_pruned,
                                out_path.display()
                            );
                        }
                        Err(err) => {
                            self.status_message = format!("Errore sanitize PDF: {err}");
                        }
                    }
                }
            }
            Message::SanitizeDestinationChosen(None) => {}
            Message::OptimizePdfDialog => {
                let Some(session) = &self.session else {
                    return Task::none();
                };
                let stem = session
                    .path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("documento");
                let suggested = format!("{stem}_ottimizzato.pdf");
                return Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_title("Ottimizza e Comprimi PDF (M6)")
                            .set_file_name(suggested)
                            .add_filter("Documento PDF", &["pdf"])
                            .save_file()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::OptimizeDestinationChosen,
                );
            }
            Message::OptimizeDestinationChosen(Some(out_path)) => {
                if let Some(session) = &self.session {
                    match optimize_pdf(
                        &session.path,
                        &out_path,
                        &OptimizeOptions::default(),
                        session.password.as_deref(),
                    ) {
                        Ok(s) => {
                            self.status_message = format!(
                                "PDF ottimizzato: {:.1} KB → {:.1} KB (-{:.1}%, {} immagini compresse, {} oggetti rimossi): {}",
                                s.original_bytes as f64 / 1024.0,
                                s.optimized_bytes as f64 / 1024.0,
                                s.saved_percent(),
                                s.images_recompressed,
                                s.objects_pruned,
                                out_path.display()
                            );
                        }
                        Err(err) => {
                            self.status_message = format!("Errore ottimizzazione PDF: {err}");
                        }
                    }
                }
            }
            Message::OptimizeDestinationChosen(None) => {}
            Message::ExportImagesDialog(fmt) => {
                if self.session.is_none() {
                    return Task::none();
                }
                return Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_title("Scegli cartella di esportazione immagini (M6)")
                            .pick_folder()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    move |folder| Message::ExportImagesFolderChosen(fmt, folder),
                );
            }
            Message::ExportImagesFolderChosen(fmt, Some(dir)) => {
                if let (Some(session), Some(backend)) = (&self.session, &self.backend) {
                    match backend.export_pages_as_images(
                        &session.path,
                        session.password.as_deref(),
                        &dir,
                        fmt,
                        150,
                        None,
                    ) {
                        Ok(files) => {
                            self.status_message = format!(
                                "Esportate {} pagine in {} ({}) in {}",
                                files.len(),
                                fmt.extension().to_uppercase(),
                                "150 DPI",
                                dir.display()
                            );
                        }
                        Err(err) => {
                            self.status_message = format!("Errore esportazione immagini: {err}");
                        }
                    }
                }
            }
            Message::ExportImagesFolderChosen(_, None) => {}
            Message::ExportTextDialog => {
                let Some(session) = &self.session else {
                    return Task::none();
                };
                let stem = session
                    .path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("documento");
                let suggested = format!("{stem}.txt");
                return Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_title("Esporta Testo Documento (.txt)")
                            .set_file_name(suggested)
                            .add_filter("File di testo", &["txt"])
                            .save_file()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::ExportTextDestinationChosen,
                );
            }
            Message::ExportTextDestinationChosen(Some(out_txt)) => {
                if let (Some(session), Some(backend)) = (&self.session, &self.backend) {
                    match backend.export_document_text(
                        &session.path,
                        session.password.as_deref(),
                        &out_txt,
                    ) {
                        Ok(pages) => {
                            self.status_message = format!(
                                "Testo estratto da {pages} pagine salvato in {}",
                                out_txt.display()
                            );
                        }
                        Err(err) => {
                            self.status_message = format!("Errore esportazione testo: {err}");
                        }
                    }
                }
            }
            Message::ExportTextDestinationChosen(None) => {}
            Message::ImportImagesToPdfDialog => {
                return Task::perform(
                    async {
                        let files = rfd::AsyncFileDialog::new()
                            .set_title("Seleziona una o più immagini da convertire in PDF (M6)")
                            .add_filter(
                                "Immagini",
                                &["png", "jpg", "jpeg", "tiff", "tif", "bmp", "webp"],
                            )
                            .pick_files()
                            .await?;
                        let paths: Vec<PathBuf> =
                            files.into_iter().map(|h| h.path().to_path_buf()).collect();
                        if paths.is_empty() {
                            return None;
                        }
                        let dest = rfd::AsyncFileDialog::new()
                            .set_title("Salva nuovo PDF da immagini...")
                            .set_file_name("immagini_importate.pdf")
                            .add_filter("Documento PDF", &["pdf"])
                            .save_file()
                            .await?
                            .path()
                            .to_path_buf();
                        Some((paths, dest))
                    },
                    Message::ImportImagesChosen,
                );
            }
            Message::ImportImagesChosen(Some((imgs, dest_pdf))) => {
                match images_to_pdf(&imgs, &dest_pdf) {
                    Ok(count) => {
                        self.load_document(dest_pdf.clone());
                        self.status_message = format!(
                            "Creato PDF da {count} immagini e aperto: {}",
                            dest_pdf.display()
                        );
                    }
                    Err(err) => {
                        self.status_message = format!("Errore importazione immagini: {err}");
                    }
                }
            }
            Message::ImportImagesChosen(None) => {}
            Message::RunOfflineOcrDialog => {
                if self.ocr_running {
                    return Task::none();
                }
                let Some(session) = &self.session else {
                    return Task::none();
                };
                let stem = session
                    .path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("documento");
                let suggested = format!("{stem}_ocr_ricercabile.pdf");
                return Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_title("Salva PDF Ricercabile con OCR Offline (M6)")
                            .set_file_name(suggested)
                            .add_filter("Documento PDF", &["pdf"])
                            .save_file()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::OcrDestinationChosen,
                );
            }
            Message::OcrDestinationChosen(Some(out_path)) => {
                let Some(session) = &self.session else {
                    return Task::none();
                };
                let src_path = session.path.clone();
                let pw = session.password.clone();
                self.ocr_running = true;
                self.status_message =
                    "OCR offline deterministico in corso (nessun cloud / nessuna AI generativa)..."
                        .to_owned();
                return Task::perform(
                    async move {
                        let cache = Arc::new(PageCache::new(64 * 1024 * 1024));
                        let backend = PdfiumBackend::bind_default(cache)
                            .map_err(|e| format!("PDFium: {e}"))?;
                        let ocr_pages = backend
                            .ocr_document_pages(&src_path, pw.as_deref(), None, 200, None)
                            .map_err(|e| format!("OCR: {e}"))?;
                        let page_count = ocr_pages.len();
                        let word_count =
                            embed_ocr_text_layer(&src_path, &out_path, &ocr_pages, pw.as_deref())
                                .map_err(|e| format!("Scrittura layer OCR: {e}"))?;
                        Ok::<_, String>((out_path, page_count, word_count))
                    },
                    Message::OcrCompleted,
                );
            }
            Message::OcrDestinationChosen(None) => {}
            Message::OcrCompleted(result) => {
                self.ocr_running = false;
                match result {
                    Ok((out_path, pages, words)) => {
                        self.load_document(out_path.clone());
                        self.status_message = format!(
                            "OCR offline completato: {words} parole ricercabili aggiunte su {pages} pagine ({})",
                            out_path.display()
                        );
                    }
                    Err(err) => {
                        self.status_message = format!("Errore OCR offline: {err}");
                    }
                }
            }
            Message::FormFieldChanged(field_id, val) => {
                if let Some(session) = &mut self.session {
                    session.set_form_value(field_id, val);
                }
            }
            Message::FormCheckboxToggled(field_id) => {
                if let Some(session) = &mut self.session {
                    let next = match session.form_values.get(&field_id).map(String::as_str) {
                        Some("true" | "Yes" | "1" | "X") => String::new(),
                        _ => "true".to_owned(),
                    };
                    session.set_form_value(field_id, next);
                }
            }
            Message::PageCursorMoved(page_index, norm_x, norm_y) => {
                let pt = NormalizedPoint::clamped(norm_x, norm_y);
                self.last_cursor_norm = Some((page_index, pt));
                if let Some(wdrag) = self.active_widget_drag.clone()
                    && wdrag.page_index == page_index
                {
                    self.apply_widget_drag(page_index, &wdrag.target, pt);
                } else if let Some(drag) = &mut self.active_drag
                    && drag.page_index == page_index
                {
                    drag.current = pt;
                    if let Some(last) = drag.points.last() {
                        let dist = (pt.x - last.x).hypot(pt.y - last.y);
                        if dist >= 0.0012 {
                            drag.points.push(pt);
                        }
                    } else {
                        drag.points.push(pt);
                    }
                    self.update_live_drag_preview(page_index);
                }
            }
            Message::PageMouseDown(page_index) => {
                if self.active_widget_drag.is_some()
                    || matches!(
                        self.active_tool,
                        ActiveTool::PanSelect | ActiveTool::EditText
                    )
                {
                    return Task::none();
                }
                let start_pt = self
                    .last_cursor_norm
                    .filter(|(idx, _)| *idx == page_index)
                    .map(|(_, p)| p)
                    .unwrap_or(NormalizedPoint::clamped(0.25, 0.25));

                self.active_drag = Some(ActiveDrag {
                    page_index,
                    start: start_pt,
                    current: start_pt,
                    points: vec![start_pt],
                });
                self.update_live_drag_preview(page_index);
            }
            Message::PageMouseUp(page_index) => {
                if let Some(wdrag) = self.active_widget_drag.take()
                    && wdrag.page_index == page_index
                {
                    self.status_message = "Posizione campo aggiornata.".to_owned();
                    return Task::none();
                }
                let Some(drag) = self.active_drag.take() else {
                    return Task::none();
                };
                if drag.page_index != page_index {
                    return Task::none();
                }
                return self.commit_drag_annotation(drag);
            }
            Message::SaveAnnotatedPdf => {
                let Some(session) = &self.session else {
                    return Task::none();
                };
                let stem = session
                    .path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("documento");
                let suggested = format!("{stem}_compilato.pdf");
                return Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_title("Salva PDF Annotato / Compilato")
                            .set_file_name(suggested)
                            .add_filter("Documento PDF", &["pdf"])
                            .save_file()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::SaveAnnotatedDestinationChosen,
                );
            }
            Message::SaveAnnotatedDestinationChosen(Some(out_path)) => {
                if let Some(session) = &mut self.session {
                    let mut filled_forms: Vec<(DetectedFormField, String)> = Vec::new();
                    for structure in self.page_structures.values() {
                        for field in &structure.form_fields {
                            if let Some(val) = session.form_values.get(&field.id)
                                && !val.trim().is_empty()
                            {
                                filled_forms.push((field.clone(), val.clone()));
                            }
                        }
                    }

                    match apply_annotations_to_pdf_with_password(
                        &session.path,
                        &out_path,
                        &session.annotations,
                        &filled_forms,
                        &session.page_rotations,
                        session.password.as_deref(),
                    ) {
                        Ok(count) => {
                            session.is_dirty = false;
                            self.status_message = format!(
                                "PDF salvato con successo ({count} elementi applicati): {}",
                                out_path.display()
                            );
                        }
                        Err(err) => {
                            self.status_message = format!("Errore salvataggio PDF: {err}");
                        }
                    }
                }
            }
            Message::SaveAnnotatedDestinationChosen(None) => {}
            Message::SearchQueryChanged(q) => {
                let cleared = q.trim().is_empty() && !self.search_page_rects.is_empty();
                self.search_query = q;
                if cleared {
                    self.search_page_rects.clear();
                    self.search_occurrences.clear();
                    self.active_match_idx = 0;
                    self.rebuild_all_overlays();
                }
            }
            Message::ExecuteSearch => {
                return self.run_search();
            }
            Message::NextSearchMatch => {
                return self.jump_to_search_match(self.active_match_idx.saturating_add(1));
            }
            Message::PrevSearchMatch => {
                if !self.search_occurrences.is_empty() {
                    let prev_idx = if self.active_match_idx == 0 {
                        self.search_occurrences.len() - 1
                    } else {
                        self.active_match_idx - 1
                    };
                    return self.jump_to_search_match(prev_idx);
                }
            }
            Message::ExtractCurrentPage => {
                let Some(session) = &self.session else {
                    return Task::none();
                };
                let suggested = format!("pagina_{}.pdf", session.current_page + 1);
                return Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_file_name(suggested)
                            .add_filter("Documento PDF", &["pdf"])
                            .save_file()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::ExtractDestinationChosen,
                );
            }
            Message::ExtractDestinationChosen(Some(out_path)) => {
                if let Some(session) = &self.session {
                    let page_1based = (session.current_page + 1) as u32;
                    match extract_pages(&session.path, &out_path, &[page_1based]) {
                        Ok(_) => {
                            self.status_message =
                                format!("Pagina {page_1based} estratta in {}", out_path.display());
                        }
                        Err(err) => {
                            self.status_message = format!("Errore estrazione: {err}");
                        }
                    }
                }
            }
            Message::ExtractDestinationChosen(None) => {}
            Message::MergeWithPdf => {
                if self.session.is_none() {
                    return Task::none();
                }
                return Task::perform(
                    async {
                        let second = rfd::AsyncFileDialog::new()
                            .set_title("Seleziona il secondo PDF da accodare")
                            .add_filter("Documento PDF", &["pdf"])
                            .pick_file()
                            .await?
                            .path()
                            .to_path_buf();
                        let dest = rfd::AsyncFileDialog::new()
                            .set_title("Salva PDF unito come...")
                            .set_file_name("unito.pdf")
                            .add_filter("Documento PDF", &["pdf"])
                            .save_file()
                            .await?
                            .path()
                            .to_path_buf();
                        Some((second, dest))
                    },
                    Message::MergeFilesChosen,
                );
            }
            Message::MergeFilesChosen(Some((second_pdf, dest_pdf))) => {
                if let Some(session) = &self.session {
                    let inputs = vec![session.path.clone(), second_pdf];
                    match merge_pdfs(&inputs, &dest_pdf) {
                        Ok(summary) => {
                            self.status_message = format!(
                                "PDF unito salvato ({} pagine totali): {}",
                                summary.total_pages,
                                summary.output_path.display()
                            );
                            self.load_document(dest_pdf);
                        }
                        Err(err) => {
                            self.status_message = format!("Errore unione PDF: {err}");
                        }
                    }
                }
            }
            Message::MergeFilesChosen(None) => {}
            Message::SaveRotatedPdf => {
                if self.session.is_none() {
                    return Task::none();
                }
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Salva PDF con pagina ruotata")
                            .set_file_name("ruotato.pdf")
                            .add_filter("Documento PDF", &["pdf"])
                            .save_file()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::SaveRotatedDestinationChosen,
                );
            }
            Message::SaveRotatedDestinationChosen(Some(out_path)) => {
                if let Some(session) = &self.session {
                    let page_num = (session.current_page + 1) as u32;
                    let deg = i64::from(session.page_rotation(session.current_page).unwrap_or(90));
                    let effective_deg = if deg == 0 { 90 } else { deg };
                    match rotate_pages(&session.path, &out_path, &[page_num], effective_deg) {
                        Ok(_) => {
                            self.status_message = format!(
                                "Salvato PDF con pagina {page_num} ruotata ({effective_deg}°): {}",
                                out_path.display()
                            );
                        }
                        Err(err) => {
                            self.status_message = format!("Errore salvataggio rotazione: {err}");
                        }
                    }
                }
            }
            Message::SaveRotatedDestinationChosen(None) => {}
        }
        Task::none()
    }

    fn build_preview_kind(&self, drag: &ActiveDrag) -> Option<AnnotationKind> {
        let glyphs = self
            .page_structures
            .get(&drag.page_index)
            .map(|s| s.glyphs.as_slice())
            .unwrap_or(&[]);

        match self.active_tool {
            ActiveTool::PanSelect | ActiveTool::EditText => None,
            ActiveTool::Highlight => {
                let rects = snap_highlight_to_text(glyphs, drag.start, drag.current);
                if rects.is_empty() {
                    None
                } else {
                    Some(AnnotationKind::Highlight {
                        rects,
                        color: self.active_color,
                    })
                }
            }
            ActiveTool::Ink => Some(AnnotationKind::Ink {
                points: drag.points.clone(),
                color: self.active_color,
                thickness_pt: 2.2,
            }),
            ActiveTool::StickyNote => Some(AnnotationKind::StickyNote {
                pos: drag.current,
                text: String::new(),
                color: self.active_color,
            }),
            ActiveTool::TextBox => Some(AnnotationKind::TextBox {
                pos: drag.current,
                text: String::new(),
                font_size_pt: self.text_font_size,
                color: self.active_color,
            }),
            ActiveTool::Redact => {
                let r = NormalizedRect::from_points(drag.start, drag.current);
                if r.width() < 0.008 && r.height() < 0.008 {
                    None
                } else {
                    Some(AnnotationKind::Redaction { rect: r })
                }
            }
        }
    }

    fn update_live_drag_preview(&mut self, page_index: usize) {
        let rot = self
            .session
            .as_ref()
            .and_then(|s| s.page_rotation(page_index))
            .unwrap_or(0);
        let preview_kind = self.active_drag.as_ref().and_then(|d| {
            let doc_drag = ActiveDrag {
                page_index: d.page_index,
                start: unrotate_point(d.start, rot),
                current: unrotate_point(d.current, rot),
                points: d.points.iter().map(|&p| unrotate_point(p, rot)).collect(),
            };
            self.build_preview_kind(&doc_drag)
        });
        self.rebuild_page_overlay(page_index, preview_kind.as_ref());
    }

    fn rebuild_page_overlay(&mut self, page_index: usize, live_preview: Option<&AnnotationKind>) {
        let Some(session) = &self.session else {
            return;
        };
        let page_annots = session.annotations_for_page(page_index);

        if let Some(item) = self
            .rendered_pages
            .iter_mut()
            .find(|i| i.page_index == page_index)
        {
            let rot = item.rotation_deg;
            let mapped_annots: Vec<PageAnnotation> = page_annots
                .iter()
                .map(|a| PageAnnotation {
                    id: a.id,
                    page_index: a.page_index,
                    kind: map_kind_for_rotation(&a.kind, rot),
                })
                .collect();
            let preview_rot = live_preview.map(|k| map_kind_for_rotation(k, rot));

            let (ov_w, ov_h) = overlay_dimensions(&item.base_bitmap);
            let search_hl = collect_search_highlights_for_page(
                &self.search_page_rects,
                &self.search_occurrences,
                self.active_match_idx,
                page_index,
                rot,
            );
            let overlay_bm = render_annotations_overlay(
                &item.base_bitmap,
                ov_w,
                ov_h,
                &mapped_annots,
                preview_rot.as_ref(),
                &search_hl,
            );
            item.overlay_handle = image::Handle::from_rgba(
                overlay_bm.width,
                overlay_bm.height,
                overlay_bm.rgba.as_ref().clone(),
            );
        }
    }

    fn rebuild_all_overlays(&mut self) {
        let page_indices: Vec<usize> = self.rendered_pages.iter().map(|i| i.page_index).collect();
        for page_idx in page_indices {
            self.rebuild_page_overlay(page_idx, None);
        }
    }

    fn apply_widget_drag(
        &mut self,
        page_index: usize,
        target: &WidgetDragTarget,
        vp: NormalizedPoint,
    ) {
        let rot = self
            .session
            .as_ref()
            .and_then(|s| s.page_rotation(page_index))
            .unwrap_or(0);

        match target {
            WidgetDragTarget::MoveFormField {
                field_id,
                offset_x,
                offset_y,
            } => {
                if let Some(structure) = self.page_structures.get_mut(&page_index)
                    && let Some(field) =
                        structure.form_fields.iter_mut().find(|f| f.id == *field_id)
                {
                    let vr = rotate_rect(field.rect, rot);
                    let fw = vr.width().max(0.015);
                    let fh = vr.height().max(0.012);
                    let nx0 = (vp.x - offset_x).clamp(0.0, (1.0 - fw).max(0.0));
                    let ny0 = (vp.y - offset_y).clamp(0.0, (1.0 - fh).max(0.0));
                    let new_vr = NormalizedRect::new(nx0, ny0, nx0 + fw, ny0 + fh);
                    field.rect = unrotate_rect(new_vr, rot);
                }
            }
            WidgetDragTarget::ResizeFormField { field_id } => {
                if let Some(structure) = self.page_structures.get_mut(&page_index)
                    && let Some(field) =
                        structure.form_fields.iter_mut().find(|f| f.id == *field_id)
                {
                    let vr = rotate_rect(field.rect, rot);
                    let nx1 = vp.x.clamp((vr.x0 + 0.025).min(1.0), 1.0);
                    let ny1 = vp.y.clamp((vr.y0 + 0.014).min(1.0), 1.0);
                    let new_vr = NormalizedRect::new(vr.x0, vr.y0, nx1, ny1);
                    field.rect = unrotate_rect(new_vr, rot);
                }
            }
            WidgetDragTarget::MoveAnnotation {
                ann_id,
                offset_x,
                offset_y,
            } => {
                if let Some(session) = &mut self.session {
                    let moved_vp = NormalizedPoint::clamped(vp.x - offset_x, vp.y - offset_y);
                    let doc_pt = unrotate_point(moved_vp, rot);
                    session.move_annotation(*ann_id, doc_pt);
                }
            }
            WidgetDragTarget::ResizeAnnotation { ann_id } => {
                if let Some(session) = &mut self.session {
                    let existing_rect = session
                        .annotations
                        .iter()
                        .find(|a| a.id == *ann_id)
                        .and_then(|a| match a.kind {
                            AnnotationKind::Image { rect, .. }
                            | AnnotationKind::TextReplace { rect, .. }
                            | AnnotationKind::Redaction { rect } => Some(rotate_rect(rect, rot)),
                            _ => None,
                        });
                    if let Some(vr) = existing_rect {
                        let nx1 = vp.x.clamp((vr.x0 + 0.03).min(1.0), 1.0);
                        let ny1 = vp.y.clamp((vr.y0 + 0.02).min(1.0), 1.0);
                        let new_vr = NormalizedRect::new(vr.x0, vr.y0, nx1, ny1);
                        session.resize_annotation(*ann_id, unrotate_rect(new_vr, rot));
                    }
                }
            }
        }
    }

    fn commit_drag_annotation(&mut self, drag: ActiveDrag) -> Task<Message> {
        let rot = self
            .session
            .as_ref()
            .and_then(|s| s.page_rotation(drag.page_index))
            .unwrap_or(0);

        // Convert view-space drag coordinates back to unrotated page coordinates if rotated.
        let doc_drag = ActiveDrag {
            page_index: drag.page_index,
            start: unrotate_point(drag.start, rot),
            current: unrotate_point(drag.current, rot),
            points: drag
                .points
                .iter()
                .map(|&p| unrotate_point(p, rot))
                .collect(),
        };

        let Some(kind) = self.build_preview_kind(&doc_drag) else {
            self.rebuild_page_overlay(drag.page_index, None);
            return Task::none();
        };
        let is_inline_editable = matches!(
            kind,
            AnnotationKind::StickyNote { .. } | AnnotationKind::TextBox { .. }
        );
        let Some(session) = &mut self.session else {
            return Task::none();
        };

        let id = self.next_annotation_id;
        self.next_annotation_id += 1;
        let page_idx = drag.page_index;

        let annotation = PageAnnotation {
            id,
            page_index: page_idx,
            kind,
        };

        let cmd = Box::new(AddAnnotationCommand { annotation });
        match self.history.apply(cmd, session) {
            Ok(()) => {
                let tool_name = match self.active_tool {
                    ActiveTool::Highlight => "Evidenziatura applicata sul testo",
                    ActiveTool::Ink => "Tratto aggiunto",
                    ActiveTool::StickyNote => {
                        "Nota inserita: scrivi direttamente dentro la nota (modalità Scorri riattivata)"
                    }
                    ActiveTool::TextBox => {
                        "Riquadro testo inserito: inizia a scrivere (modalità Scorri riattivata)"
                    }
                    ActiveTool::EditText => "Blocco testo in modifica",
                    ActiveTool::Redact => {
                        "Area di redazione marcata: clicca 'Applica Redazione...' per rimuovere i dati in modo irreversibile"
                    }
                    ActiveTool::PanSelect => "Annotazione aggiunta",
                };
                self.status_message = format!(
                    "{tool_name} (pag. {}). Clicca 'Salva PDF' per salvare.",
                    page_idx + 1
                );
                // Zero-flash: update ONLY the transparent overlay layer without re-rendering base PDF!
                self.rebuild_page_overlay(page_idx, None);
                if is_inline_editable {
                    self.active_tool = ActiveTool::PanSelect;
                    return iced::widget::operation::focus(annot_input_id(id));
                }
            }
            Err(err) => {
                self.status_message = format!("Errore applicazione annotazione: {err}");
            }
        }
        Task::none()
    }

    fn ensure_page_structure(&mut self, page_idx: usize) {
        if self.page_structures.contains_key(&page_idx) {
            return;
        }
        if self.page_structures.len() >= 48 {
            let visible: Vec<usize> = self.rendered_pages.iter().map(|p| p.page_index).collect();
            self.page_structures
                .retain(|k, _| *k == page_idx || visible.contains(k));
        }
        let (Some(session), Some(backend)) = (&mut self.session, &self.backend) else {
            return;
        };
        if let Ok(structure) = backend.extract_page_structure_with_password(
            &session.path,
            session.password.as_deref(),
            page_idx,
        ) {
            for field in &structure.form_fields {
                if !field.initial_value.is_empty() && !session.form_values.contains_key(&field.id) {
                    session
                        .form_values
                        .insert(field.id.clone(), field.initial_value.clone());
                }
            }
            self.page_structures.insert(page_idx, structure);
        }
    }

    fn save_preferences(&self) {
        let _ = self.preferences.save_default();
    }

    fn active_match_focus_y(&self, page_index: usize) -> Option<f32> {
        let (_, occ_idx) = self
            .search_occurrences
            .get(self.active_match_idx)
            .copied()?;
        let rects = self.search_page_rects.get(&page_index)?.get(occ_idx)?;
        let first_rect = rects.first()?;
        let rot = self
            .session
            .as_ref()
            .and_then(|s| s.page_rotation(page_index))
            .unwrap_or(0);
        Some(rotate_rect(*first_rect, rot).y0)
    }

    fn scroll_to_page_offset(
        &self,
        target_page: usize,
        focus_norm_y: Option<f32>,
    ) -> Task<Message> {
        let Some(session) = &self.session else {
            return Task::none();
        };
        let chunk_size = if session.view_mode == ViewMode::TwoPage {
            2
        } else {
            1
        };

        let mut y = 24.0_f32;
        for row_items in self.rendered_pages.chunks(chunk_size) {
            if let Some(target_item) = row_items.iter().find(|i| i.page_index == target_page) {
                let inner_y = focus_norm_y
                    .map(|ny| (ny.clamp(0.0, 1.0) * target_item.display_height - 90.0).max(0.0))
                    .unwrap_or(0.0);
                let scroll_y =
                    (y + inner_y - if focus_norm_y.is_none() { 12.0 } else { 0.0 }).max(0.0);
                return iced::widget::operation::scroll_to(
                    workspace_scroll_id(),
                    iced::widget::operation::AbsoluteOffset {
                        x: None,
                        y: Some(scroll_y),
                    },
                );
            }
            let row_h = row_items
                .iter()
                .map(|i| i.display_height)
                .fold(0.0_f32, f32::max)
                + 25.0;
            y += row_h + 22.0;
        }
        Task::none()
    }

    fn jump_to_search_match(&mut self, idx: usize) -> Task<Message> {
        if self.search_occurrences.is_empty() {
            return Task::none();
        }
        self.active_match_idx = idx % self.search_occurrences.len();
        let (target_page, _) = self.search_occurrences[self.active_match_idx];
        let already_rendered = self
            .rendered_pages
            .iter()
            .any(|item| item.page_index == target_page);
        if let Some(session) = &mut self.session {
            let _ = session.set_current_page(target_page);
        }
        if already_rendered {
            self.rebuild_all_overlays();
        } else {
            self.refresh_active_render();
        }
        let focus_y = self.active_match_focus_y(target_page);
        self.scroll_to_page_offset(target_page, focus_y)
    }

    fn run_search(&mut self) -> Task<Message> {
        self.search_page_rects.clear();
        self.search_occurrences.clear();
        self.active_match_idx = 0;

        let needle = self.search_query.trim().to_owned();
        if needle.is_empty() {
            self.rebuild_all_overlays();
            return Task::none();
        }

        let (Some(session), Some(backend)) = (&mut self.session, &self.backend) else {
            return Task::none();
        };

        let pages_hits = match backend.search_document_highlights_with_password(
            &session.path,
            session.password.as_deref(),
            &needle,
        ) {
            Ok(hits) => hits,
            Err(err) => {
                self.status_message = format!("Errore ricerca PDF: {err}");
                return Task::none();
            }
        };

        let matched_pages = pages_hits.len();
        for (page_idx, occs) in pages_hits {
            for occ_idx in 0..occs.len() {
                self.search_occurrences.push((page_idx, occ_idx));
            }
            self.search_page_rects.insert(page_idx, occs);
        }

        if let Some(&(first_page, _)) = self.search_occurrences.first() {
            let total_hits = self.search_occurrences.len();
            let already_rendered = self
                .rendered_pages
                .iter()
                .any(|item| item.page_index == first_page);
            let _ = session.set_current_page(first_page);
            self.status_message =
                format!("Trovate {total_hits} occorrenze in {matched_pages} pagine.");
            if already_rendered {
                self.rebuild_all_overlays();
            } else {
                self.refresh_active_render();
            }
            let focus_y = self.active_match_focus_y(first_page);
            return self.scroll_to_page_offset(first_page, focus_y);
        } else {
            self.status_message = format!("Nessun risultato per \"{}\".", self.search_query);
            self.rebuild_all_overlays();
        }
        Task::none()
    }

    fn apply_rotate(&mut self, delta_deg: i16) {
        if let Some(session) = &mut self.session {
            let cmd = Box::new(RotateViewCommand {
                page_index: session.current_page,
                delta_deg,
            });
            match self.history.apply(cmd, session) {
                Ok(()) => {
                    self.status_message = format!("Pagina {} ruotata.", session.current_page + 1);
                    self.refresh_active_render();
                }
                Err(err) => self.status_message = format!("Errore rotazione: {err}"),
            }
        }
    }

    fn load_document(&mut self, path: PathBuf) {
        self.load_document_with_password(path, None);
    }

    fn load_document_with_password(&mut self, path: PathBuf, password: Option<String>) {
        if let (Some(prev), Some(backend)) = (&self.session, &self.backend) {
            backend.invalidate_document(prev.id);
        }
        let doc_id = self.next_doc_id;
        self.next_doc_id += 1;
        self.thumbnails.clear();
        self.page_structures.clear();
        self.image_annot_handles.clear();
        self.search_page_rects.clear();
        self.search_occurrences.clear();
        self.active_match_idx = 0;
        self.active_drag = None;
        self.active_widget_drag = None;
        self.show_forms = true;

        if let Some(backend) = &self.backend {
            match backend.inspect_document(&path, password.as_deref()) {
                Ok(info) => {
                    self.pending_encrypted_path = None;
                    self.unlock_password_input.clear();
                    let count = info.pages.len();
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("documento.pdf");
                    let mut new_session =
                        DocumentSession::new(doc_id, path.clone(), info.metadata, info.pages);
                    new_session.password = password;
                    new_session.view_mode = self.preferences.view_mode;
                    let _ = new_session.set_zoom(self.preferences.zoom);
                    self.session = Some(new_session);
                    self.history = CommandHistory::new();
                    self.refresh_active_render();
                    let form_count: usize = self
                        .page_structures
                        .values()
                        .map(|s| s.form_fields.len())
                        .sum();
                    self.status_message = if form_count > 0 {
                        format!("{name} — {count} pagine • {form_count} campi modulo pronti")
                    } else {
                        format!("{name} — {count} pagine")
                    };
                    if self.show_pages_sidebar {
                        self.refresh_thumbnails();
                    }
                    return;
                }
                Err(err) => {
                    let err_str = err.to_string();
                    if err_str.to_ascii_lowercase().contains("password")
                        || inspect_pdf(&path)
                            .map(|i| i.metadata.is_encrypted)
                            .unwrap_or(false)
                    {
                        self.pending_encrypted_path = Some(path.clone());
                        self.status_message = if password.is_some() {
                            "Password non corretta: riprova a sbloccare il PDF protetto.".to_owned()
                        } else {
                            "PDF protetto da password: inserisci la password nella barra in alto."
                                .to_owned()
                        };
                        return;
                    }
                    self.status_message = format!("Errore caricamento PDF: {err}");
                }
            }
        }

        match inspect_pdf(&path) {
            Ok(info) => {
                let pages = vec![
                    PageDimension {
                        width_pt: 595.0,
                        height_pt: 842.0,
                    };
                    info.page_count
                ];
                let mut new_session = DocumentSession::new(doc_id, path, info.metadata, pages);
                new_session.view_mode = self.preferences.view_mode;
                let _ = new_session.set_zoom(self.preferences.zoom);
                self.session = Some(new_session);
                self.history = CommandHistory::new();
                self.rendered_pages.clear();
                self.status_message = format!(
                    "Documento caricato ({} pagine), ma pdfium.dll non è stato trovato.",
                    info.page_count
                );
            }
            Err(err) => {
                self.status_message = format!("Impossibile aprire il file: {err}");
            }
        }
    }

    fn refresh_thumbnails(&mut self) {
        let (Some(session), Some(backend)) = (&self.session, &self.backend) else {
            return;
        };

        let thumbs = match backend.render_thumbnails_batch_with_password(
            session.id,
            &session.path,
            session.password.as_deref(),
            &session.page_rotations,
            40,
            160,
        ) {
            Ok(rendered) => rendered
                .into_iter()
                .map(|(idx, bm)| {
                    (
                        idx,
                        image::Handle::from_rgba(bm.width, bm.height, bm.rgba.as_ref().clone()),
                    )
                })
                .collect(),
            Err(_) => Vec::new(),
        };
        self.thumbnails = thumbs;
    }

    fn refresh_active_render(&mut self) {
        let Some(session_snapshot) = self.session.clone() else {
            self.rendered_pages.clear();
            return;
        };

        let indices: Vec<usize> = match session_snapshot.view_mode {
            ViewMode::SinglePage => vec![session_snapshot.current_page],
            ViewMode::TwoPage | ViewMode::ContinuousScroll => {
                let total = session_snapshot.page_count();
                let start = session_snapshot.current_page.saturating_sub(2);
                let end = (start + MAX_CONTINUOUS_RENDER_PAGES).min(total);
                (start..end).collect()
            }
        };

        let scale_mult = if session_snapshot.view_mode == ViewMode::TwoPage {
            0.82
        } else {
            1.28
        };

        for &page_idx in &indices {
            self.ensure_page_structure(page_idx);
        }

        let Some(backend) = &self.backend else {
            return;
        };
        let mut items = Vec::with_capacity(indices.len());
        for page_idx in indices {
            let rot = session_snapshot.page_rotation(page_idx).unwrap_or(0);
            let dims = session_snapshot
                .pages
                .get(page_idx)
                .copied()
                .unwrap_or(PageDimension {
                    width_pt: 595.0,
                    height_pt: 842.0,
                });
            let effective_width_pt = if rot % 180 != 0 {
                dims.height_pt
            } else {
                dims.width_pt
            };
            let display_width =
                (effective_width_pt * scale_mult * session_snapshot.zoom).clamp(200.0, 2600.0);
            let render_px_width = ((display_width * 1.5).round() as u32).clamp(320, 3840);

            match backend.render_page_with_password(
                session_snapshot.id,
                &session_snapshot.path,
                session_snapshot.password.as_deref(),
                page_idx,
                render_px_width,
                rot,
            ) {
                Ok(base_bitmap) => {
                    let aspect = base_bitmap.height as f32 / base_bitmap.width.max(1) as f32;
                    let display_height = (display_width * aspect).max(100.0);
                    let base_handle = image::Handle::from_rgba(
                        base_bitmap.width,
                        base_bitmap.height,
                        base_bitmap.rgba.as_ref().clone(),
                    );

                    let page_annots: Vec<PageAnnotation> = session_snapshot
                        .annotations_for_page(page_idx)
                        .into_iter()
                        .map(|a| PageAnnotation {
                            id: a.id,
                            page_index: a.page_index,
                            kind: map_kind_for_rotation(&a.kind, rot),
                        })
                        .collect();
                    let (ov_w, ov_h) = overlay_dimensions(&base_bitmap);
                    let search_hl = collect_search_highlights_for_page(
                        &self.search_page_rects,
                        &self.search_occurrences,
                        self.active_match_idx,
                        page_idx,
                        rot,
                    );
                    let overlay_bm = render_annotations_overlay(
                        &base_bitmap,
                        ov_w,
                        ov_h,
                        &page_annots,
                        None,
                        &search_hl,
                    );
                    let overlay_handle = image::Handle::from_rgba(
                        overlay_bm.width,
                        overlay_bm.height,
                        overlay_bm.rgba.as_ref().clone(),
                    );

                    items.push(RenderedPageItem {
                        page_index: page_idx,
                        rotation_deg: rot,
                        base_bitmap,
                        base_handle,
                        overlay_handle,
                        display_width,
                        display_height,
                    });
                }
                Err(err) => {
                    self.status_message =
                        format!("Errore rendering pagina {}: {err}", page_idx + 1);
                }
            }
        }

        self.rendered_pages = items;
    }

    fn view(&self) -> Element<'_, Message> {
        let mut root = column![self.view_toolbar()]
            .width(Length::Fill)
            .height(Length::Fill);

        if self.pending_encrypted_path.is_some() {
            root = root.push(self.view_unlock_bar());
        }

        if self.show_search_bar && self.session.is_some() {
            root = root.push(self.view_search_bar());
        }

        if self.show_annot_bar && self.session.is_some() {
            root = root.push(self.view_annot_bar());
        }

        if self.show_tools_bar && self.session.is_some() {
            root = root.push(self.view_tools_bar());
        }

        if self.show_encrypt_bar && self.session.is_some() {
            root = root.push(self.view_encrypt_bar());
        }

        root = root.push(self.view_workspace()).push(self.view_statusbar());
        root.into()
    }

    fn view_toolbar(&self) -> Element<'_, Message> {
        let mut left = row![
            toolbar_btn("Apri PDF", Some(Message::OpenFileDialog), true),
            toolbar_btn("Da Immagini", Some(Message::ImportImagesToPdfDialog), false),
            toolbar_btn("Demo", Some(Message::CreateAndOpenSample), false),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        if self.session.is_some() {
            let detected_count: usize = self
                .page_structures
                .values()
                .map(|s| s.form_fields.len())
                .sum();

            left = left
                .push(divider())
                .push(toolbar_btn(
                    "Pagine",
                    Some(Message::TogglePagesSidebar),
                    self.show_pages_sidebar,
                ))
                .push(toolbar_btn(
                    "Cerca",
                    Some(Message::ToggleSearchBar),
                    self.show_search_bar,
                ))
                .push(toolbar_btn(
                    "Modifica",
                    Some(Message::ToggleAnnotBar),
                    self.show_annot_bar,
                ))
                .push(toolbar_btn(
                    "Strumenti",
                    Some(Message::ToggleToolsBar),
                    self.show_tools_bar,
                ));

            if detected_count > 0 {
                left = left.push(toolbar_btn(
                    format!("Moduli ({detected_count})"),
                    Some(Message::ToggleFormsMode),
                    self.show_forms,
                ));
            }
        }

        let center: Element<'_, Message> = if let Some(session) = &self.session {
            let page_text = format!(
                "Pag. {} / {}",
                session.current_page + 1,
                session.page_count().max(1)
            );
            let zoom_text = format!("{}%", (session.zoom * 100.0).round() as u32);
            let mode_label = match session.view_mode {
                ViewMode::ContinuousScroll => "Vista: Continua",
                ViewMode::TwoPage => "Vista: 2 Pagine",
                ViewMode::SinglePage => "Vista: Singola",
            };

            let prev_msg = (session.current_page > 0).then_some(Message::PrevPage);
            let next_msg =
                (session.current_page + 1 < session.page_count()).then_some(Message::NextPage);

            row![
                toolbar_btn("‹", prev_msg, false),
                container(
                    text(page_text)
                        .size(13)
                        .color(Color::from_rgb8(215, 220, 228))
                )
                .padding([0, 6]),
                toolbar_btn("›", next_msg, false),
                divider(),
                toolbar_btn("−", Some(Message::ZoomOut), false),
                toolbar_btn(zoom_text, Some(Message::ZoomReset), false),
                toolbar_btn("+", Some(Message::ZoomIn), false),
                divider(),
                toolbar_btn(mode_label, Some(Message::CycleViewMode), false),
                toolbar_btn("↺", Some(Message::RotateLeft), false),
                toolbar_btn("↻", Some(Message::RotateRight), false),
            ]
            .spacing(5)
            .align_y(Alignment::Center)
            .into()
        } else {
            space::horizontal().into()
        };

        let mut right = row![].spacing(5).align_y(Alignment::Center);
        if !self.is_default_pdf_app {
            right = right.push(toolbar_btn(
                "Imposta come predefinito",
                Some(Message::SetDefaultPdfApp),
                false,
            ));
        }
        if let Some(session) = &self.session {
            right = right
                .push(toolbar_btn(
                    "Salva PDF",
                    Some(Message::SaveAnnotatedPdf),
                    session.is_dirty,
                ))
                .push(toolbar_btn(
                    "Estrai Pag.",
                    Some(Message::ExtractCurrentPage),
                    false,
                ))
                .push(toolbar_btn(
                    "Unisci PDF",
                    Some(Message::MergeWithPdf),
                    false,
                ))
                .push(divider())
                .push(toolbar_btn(
                    "↶",
                    self.history.can_undo().then_some(Message::Undo),
                    false,
                ))
                .push(toolbar_btn(
                    "↷",
                    self.history.can_redo().then_some(Message::Redo),
                    false,
                ))
                .push(toolbar_btn(
                    "Info",
                    Some(Message::ToggleInspector),
                    self.show_inspector,
                ));
        }

        let bar = row![
            left,
            space::horizontal(),
            center,
            space::horizontal(),
            right
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill);

        container(bar)
            .width(Length::Fill)
            .height(Length::Fixed(44.0))
            .padding([6, 12])
            .center_y(Length::Fixed(44.0))
            .style(toolbar_container_style)
            .into()
    }

    fn view_annot_bar(&self) -> Element<'_, Message> {
        let mut bar = row![
            toolbar_btn(
                "Scorri",
                Some(Message::SelectTool(ActiveTool::PanSelect)),
                self.active_tool == ActiveTool::PanSelect,
            ),
            toolbar_btn(
                "Evidenzia",
                Some(Message::SelectTool(ActiveTool::Highlight)),
                self.active_tool == ActiveTool::Highlight,
            ),
            toolbar_btn(
                "Penna",
                Some(Message::SelectTool(ActiveTool::Ink)),
                self.active_tool == ActiveTool::Ink,
            ),
            toolbar_btn(
                "Nota",
                Some(Message::SelectTool(ActiveTool::StickyNote)),
                self.active_tool == ActiveTool::StickyNote,
            ),
            toolbar_btn(
                "Testo",
                Some(Message::SelectTool(ActiveTool::TextBox)),
                self.active_tool == ActiveTool::TextBox,
            ),
            toolbar_btn(
                "Modifica Testo",
                Some(Message::SelectTool(ActiveTool::EditText)),
                self.active_tool == ActiveTool::EditText,
            ),
            toolbar_btn("Immagine", Some(Message::PickInsertImage), false),
            toolbar_btn(
                "Oscura",
                Some(Message::SelectTool(ActiveTool::Redact)),
                self.active_tool == ActiveTool::Redact,
            ),
            divider(),
            text("Colore:")
                .size(12)
                .color(Color::from_rgb8(165, 174, 188)),
        ]
        .spacing(5)
        .align_y(Alignment::Center);

        for c in [
            AnnotationColor::Yellow,
            AnnotationColor::Red,
            AnnotationColor::Blue,
            AnnotationColor::Green,
            AnnotationColor::Black,
        ] {
            bar = bar.push(color_pill_btn(c, self.active_color == c));
        }

        if self.active_tool == ActiveTool::TextBox {
            bar = bar
                .push(divider())
                .push(toolbar_btn("A−", Some(Message::FontSizeSmaller), false))
                .push(
                    text(format!("{:.0}pt", self.text_font_size))
                        .size(12)
                        .color(Color::from_rgb8(195, 202, 214)),
                )
                .push(toolbar_btn("A+", Some(Message::FontSizeLarger), false));
        }

        if self
            .session
            .as_ref()
            .is_some_and(DocumentSession::has_pending_redactions)
        {
            bar = bar.push(divider()).push(toolbar_btn(
                "Applica Redazione...",
                Some(Message::ApplyRedactionsDialog),
                true,
            ));
        }

        bar = bar
            .push(divider())
            .push(toolbar_btn(
                "Pulisci Pag.",
                Some(Message::ClearPageAnnotations),
                false,
            ))
            .push(space::horizontal())
            .push(toolbar_btn("✕", Some(Message::ToggleAnnotBar), false));

        container(bar)
            .width(Length::Fill)
            .height(Length::Fixed(40.0))
            .padding([4, 12])
            .center_y(Length::Fixed(40.0))
            .style(searchbar_style)
            .into()
    }

    fn view_tools_bar(&self) -> Element<'_, Message> {
        let is_encrypted = self
            .session
            .as_ref()
            .is_some_and(|s| s.metadata.is_encrypted);
        let ocr_label = if self.ocr_running {
            "OCR in corso..."
        } else {
            "OCR Offline (Ricercabile)"
        };

        let mut bar = row![
            toolbar_btn(
                "Cifra AES-256",
                Some(Message::ToggleEncryptBar),
                self.show_encrypt_bar,
            ),
            toolbar_btn(
                "Rimuovi Password",
                is_encrypted.then_some(Message::DecryptPdfDialog),
                false,
            ),
            toolbar_btn("Sanitize Metadati", Some(Message::SanitizePdfDialog), false),
            divider(),
            toolbar_btn("Ottimizza PDF", Some(Message::OptimizePdfDialog), false),
            divider(),
            toolbar_btn(
                "Esporta PNG",
                Some(Message::ExportImagesDialog(ExportImageFormat::Png)),
                false,
            ),
            toolbar_btn(
                "JPEG",
                Some(Message::ExportImagesDialog(ExportImageFormat::Jpeg)),
                false,
            ),
            toolbar_btn(
                "TIFF",
                Some(Message::ExportImagesDialog(ExportImageFormat::Tiff)),
                false,
            ),
            toolbar_btn("TXT", Some(Message::ExportTextDialog), false),
            divider(),
            toolbar_btn(
                ocr_label,
                (!self.ocr_running).then_some(Message::RunOfflineOcrDialog),
                false,
            ),
        ]
        .spacing(5)
        .align_y(Alignment::Center);

        bar = bar.push(space::horizontal()).push(toolbar_btn(
            "✕",
            Some(Message::ToggleToolsBar),
            false,
        ));

        container(bar)
            .width(Length::Fill)
            .height(Length::Fixed(40.0))
            .padding([4, 12])
            .center_y(Length::Fixed(40.0))
            .style(searchbar_style)
            .into()
    }

    fn view_encrypt_bar(&self) -> Element<'_, Message> {
        let bar = row![
            text("AES-256:")
                .size(12)
                .color(Color::from_rgb8(215, 222, 232)),
            text_input("Password apertura (utente)...", &self.encrypt_user_pw)
                .secure(true)
                .on_input(Message::EncryptUserPwChanged)
                .padding([4, 8])
                .size(12)
                .width(Length::Fixed(185.0)),
            text_input("Password permessi (opzionale)...", &self.encrypt_owner_pw)
                .secure(true)
                .on_input(Message::EncryptOwnerPwChanged)
                .padding([4, 8])
                .size(12)
                .width(Length::Fixed(190.0)),
            toolbar_btn(
                if self.encrypt_allow_print {
                    "✓ Stampa"
                } else {
                    "✕ Stampa"
                },
                Some(Message::ToggleEncryptPrint),
                self.encrypt_allow_print,
            ),
            toolbar_btn(
                if self.encrypt_allow_copy {
                    "✓ Copia"
                } else {
                    "✕ Copia"
                },
                Some(Message::ToggleEncryptCopy),
                self.encrypt_allow_copy,
            ),
            toolbar_btn(
                if self.encrypt_allow_modify {
                    "✓ Modifica"
                } else {
                    "✕ Modifica"
                },
                Some(Message::ToggleEncryptModify),
                self.encrypt_allow_modify,
            ),
            toolbar_btn(
                "Salva PDF Cifrato...",
                Some(Message::SaveEncryptedPdfDialog),
                true,
            ),
            space::horizontal(),
            toolbar_btn("✕", Some(Message::ToggleEncryptBar), false),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        container(bar)
            .width(Length::Fill)
            .height(Length::Fixed(40.0))
            .padding([4, 12])
            .center_y(Length::Fixed(40.0))
            .style(searchbar_style)
            .into()
    }

    fn view_unlock_bar(&self) -> Element<'_, Message> {
        let name = self
            .pending_encrypted_path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("PDF cifrato");
        let bar = row![
            text(format!("🔒 {name} richiede password:"))
                .size(13)
                .color(Color::from_rgb8(236, 212, 160)),
            text_input(
                "Inserisci password e premi Invio...",
                &self.unlock_password_input
            )
            .secure(true)
            .on_input(Message::UnlockPasswordChanged)
            .on_submit(Message::SubmitUnlockPassword)
            .padding([5, 10])
            .size(13)
            .width(Length::Fixed(240.0)),
            toolbar_btn("Sblocca", Some(Message::SubmitUnlockPassword), true),
            toolbar_btn("Annulla", Some(Message::CancelUnlockPassword), false),
            space::horizontal(),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        container(bar)
            .width(Length::Fill)
            .height(Length::Fixed(40.0))
            .padding([4, 14])
            .center_y(Length::Fixed(40.0))
            .style(searchbar_style)
            .into()
    }

    fn view_search_bar(&self) -> Element<'_, Message> {
        let match_info = if self.search_occurrences.is_empty() {
            "Nessuna corrispondenza attiva".to_owned()
        } else {
            let (page_idx, _) = self.search_occurrences[self.active_match_idx];
            format!(
                " Risultato {}/{} (Pag. {}) ",
                self.active_match_idx + 1,
                self.search_occurrences.len(),
                page_idx + 1,
            )
        };

        let has_matches = !self.search_occurrences.is_empty();
        let bar = row![
            text("Trova nel PDF:")
                .size(13)
                .color(Color::from_rgb8(180, 188, 202)),
            text_input("Inserisci testo e premi Invio...", &self.search_query)
                .id(search_input_id())
                .on_input(Message::SearchQueryChanged)
                .on_submit(Message::ExecuteSearch)
                .padding([5, 10])
                .size(13)
                .width(Length::Fixed(280.0)),
            toolbar_btn("Trova", Some(Message::ExecuteSearch), true),
            toolbar_btn(
                "‹ Prec.",
                has_matches.then_some(Message::PrevSearchMatch),
                false
            ),
            toolbar_btn(
                "Succ. ›",
                has_matches.then_some(Message::NextSearchMatch),
                false
            ),
            text(match_info)
                .size(12)
                .color(Color::from_rgb8(155, 165, 180)),
            space::horizontal(),
            toolbar_btn("Chiudi ✕", Some(Message::ToggleSearchBar), false),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        container(bar)
            .width(Length::Fill)
            .height(Length::Fixed(38.0))
            .padding([4, 14])
            .center_y(Length::Fixed(38.0))
            .style(searchbar_style)
            .into()
    }

    fn view_workspace(&self) -> Element<'_, Message> {
        let Some(session) = &self.session else {
            return self.view_empty_state();
        };

        let interactive = !matches!(
            self.active_tool,
            ActiveTool::PanSelect | ActiveTool::EditText
        );
        let edit_text_mode = self.active_tool == ActiveTool::EditText;

        let canvas_content: Element<'_, Message> = if !self.rendered_pages.is_empty() {
            let mut pages_col = column![]
                .spacing(22)
                .padding([24, 32])
                .width(Length::Fill)
                .align_x(Alignment::Center);

            if session.view_mode == ViewMode::TwoPage {
                for pair in self.rendered_pages.chunks(2) {
                    let mut pair_row = row![].spacing(20).align_y(Alignment::Start);
                    for item in pair {
                        let page_annots = session.annotations_for_page(item.page_index);
                        let fields = self
                            .page_structures
                            .get(&item.page_index)
                            .map(|s| s.form_fields.as_slice())
                            .unwrap_or(&[]);
                        let text_blocks = self
                            .page_structures
                            .get(&item.page_index)
                            .map(|s| s.text_blocks.as_slice())
                            .unwrap_or(&[]);
                        let is_dragging = self
                            .active_drag
                            .as_ref()
                            .is_some_and(|d| d.page_index == item.page_index)
                            || self
                                .active_widget_drag
                                .as_ref()
                                .is_some_and(|w| w.page_index == item.page_index);
                        pair_row = pair_row.push(render_page_card(
                            item,
                            session.page_count(),
                            interactive,
                            edit_text_mode,
                            is_dragging,
                            self.show_forms && !interactive && !edit_text_mode,
                            &page_annots,
                            &self.image_annot_handles,
                            text_blocks,
                            fields,
                            &session.form_values,
                            session.zoom,
                        ));
                    }
                    pages_col = pages_col.push(pair_row);
                }
            } else {
                for item in &self.rendered_pages {
                    let page_annots = session.annotations_for_page(item.page_index);
                    let fields = self
                        .page_structures
                        .get(&item.page_index)
                        .map(|s| s.form_fields.as_slice())
                        .unwrap_or(&[]);
                    let text_blocks = self
                        .page_structures
                        .get(&item.page_index)
                        .map(|s| s.text_blocks.as_slice())
                        .unwrap_or(&[]);
                    let is_dragging = self
                        .active_drag
                        .as_ref()
                        .is_some_and(|d| d.page_index == item.page_index)
                        || self
                            .active_widget_drag
                            .as_ref()
                            .is_some_and(|w| w.page_index == item.page_index);
                    pages_col = pages_col.push(render_page_card(
                        item,
                        session.page_count(),
                        interactive,
                        edit_text_mode,
                        is_dragging,
                        self.show_forms && !interactive && !edit_text_mode,
                        &page_annots,
                        &self.image_annot_handles,
                        text_blocks,
                        fields,
                        &session.form_values,
                        session.zoom,
                    ));
                }
            }

            let mut wheel_guard = mouse_area(pages_col);
            if self.ctrl_pressed {
                wheel_guard = wheel_guard.on_scroll(Message::CtrlWheelZoom);
            }

            scrollable(wheel_guard)
                .id(workspace_scroll_id())
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else {
            container(
                column![
                    text("Impossibile renderizzare la pagina").size(18),
                    text(&self.status_message)
                        .size(13)
                        .color(Color::from_rgb8(160, 168, 180)),
                ]
                .spacing(8)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        };

        let center_viewport = container(canvas_content)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(canvas_backdrop_style);

        let mut layout = row![].width(Length::Fill).height(Length::Fill);

        if self.show_pages_sidebar {
            layout = layout.push(self.view_pages_sidebar(session));
        }

        layout = layout.push(center_viewport);

        if self.show_inspector {
            layout = layout.push(self.view_inspector_panel(session));
        }

        layout.into()
    }

    fn view_empty_state(&self) -> Element<'_, Message> {
        let card = container(
            column![
                text(format!("FerroPDF v{APP_VERSION}"))
                    .size(30)
                    .color(Color::from_rgb8(238, 242, 248)),
                text("Lettore ed Editor PDF Open-Source in Rust")
                    .size(14)
                    .color(Color::from_rgb8(152, 160, 175)),
                row![
                    toolbar_btn("Apri un file PDF...", Some(Message::OpenFileDialog), true),
                    toolbar_btn("Apri PDF Demo", Some(Message::CreateAndOpenSample), false),
                ]
                .spacing(10),
            ]
            .spacing(16)
            .align_x(Alignment::Center),
        )
        .padding([36, 48])
        .style(welcome_card_style);

        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(canvas_backdrop_style)
            .into()
    }

    fn view_pages_sidebar(&self, session: &DocumentSession) -> Element<'_, Message> {
        let mut list = column![
            text("MINIATURE PAGINE")
                .size(11)
                .color(Color::from_rgb8(140, 148, 164))
        ]
        .spacing(10)
        .align_x(Alignment::Center)
        .width(Length::Fill);

        for idx in 0..session.page_count() {
            let is_active = idx == session.current_page;
            let thumb_img = self.thumbnails.iter().find(|(i, _)| *i == idx);

            let item_content: Element<'_, Message> = if let Some((_, handle)) = thumb_img {
                column![
                    image(handle.clone()).width(Length::Fixed(110.0)),
                    text(format!("{}", idx + 1)).size(12),
                ]
                .spacing(4)
                .align_x(Alignment::Center)
                .into()
            } else {
                text(format!("Pagina {}", idx + 1)).size(13).into()
            };

            let btn = button(
                container(item_content)
                    .width(Length::Fill)
                    .center_x(Length::Fill),
            )
            .width(Length::Fill)
            .padding(8)
            .style(move |theme, status| sidebar_item_style(theme, status, is_active))
            .on_press(Message::SelectPage(idx));

            list = list.push(btn);
        }

        container(scrollable(list))
            .width(Length::Fixed(168.0))
            .height(Length::Fill)
            .padding(10)
            .style(side_panel_style)
            .into()
    }

    fn view_inspector_panel(&self, session: &DocumentSession) -> Element<'_, Message> {
        let rot = session.page_rotation(session.current_page).unwrap_or(0);
        let dims = session
            .pages
            .get(session.current_page)
            .map(|d| {
                let mm_w = d.width_pt * 25.4 / 72.0;
                let mm_h = d.height_pt * 25.4 / 72.0;
                format!(
                    "{mm_w:.0} × {mm_h:.0} mm ({:.0}×{:.0} pt)",
                    d.width_pt, d.height_pt
                )
            })
            .unwrap_or_else(|| "-".to_owned());

        let page_annot_count = session.annotations_for_page(session.current_page).len();
        let total_annot_count = session.annotations.len();
        let forms_on_page = self
            .page_structures
            .get(&session.current_page)
            .map_or(0, |s| s.form_fields.len());

        let info_col = column![
            text("PROPRIETÀ DOCUMENTO")
                .size(11)
                .color(Color::from_rgb8(140, 148, 164)),
            prop_row(
                "File",
                session
                    .path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("-")
            ),
            prop_row("Titolo", session.metadata.title.as_deref().unwrap_or("-")),
            prop_row("Autore", session.metadata.author.as_deref().unwrap_or("-")),
            prop_row("Versione PDF", &session.metadata.pdf_version),
            prop_row("Pagine", &session.page_count().to_string()),
            prop_row("Formato", &dims),
            prop_row("Rotazione vista", &format!("{rot}°")),
            prop_row(
                "Annotazioni (Pag. / Tot.)",
                &format!("{page_annot_count} / {total_annot_count}")
            ),
            prop_row("Campi modulo rilevati", &forms_on_page.to_string()),
            divider(),
            text("AZIONI RAPIDE PDF")
                .size(11)
                .color(Color::from_rgb8(140, 148, 164)),
            toolbar_btn(
                "Salva PDF Modificato...",
                Some(Message::SaveAnnotatedPdf),
                session.is_dirty,
            ),
            toolbar_btn(
                "Salva Copia Ruotata...",
                Some(Message::SaveRotatedPdf),
                false
            ),
            toolbar_btn(
                "Estrai Pagina Corrente...",
                Some(Message::ExtractCurrentPage),
                false
            ),
            toolbar_btn(
                "Unisci con altro PDF...",
                Some(Message::MergeWithPdf),
                false
            ),
        ]
        .spacing(10);

        container(scrollable(info_col))
            .width(Length::Fixed(245.0))
            .height(Length::Fill)
            .padding(14)
            .style(side_panel_style)
            .into()
    }

    fn view_statusbar(&self) -> Element<'_, Message> {
        let right_info = if let Some(session) = &self.session {
            format!(
                "Annotazioni: {}   •   Campi: {}   •   Pag. {} / {}   •   Zoom {}%   •   v{APP_VERSION}",
                session.annotations.len(),
                session.form_values.len(),
                session.current_page + 1,
                session.page_count(),
                (session.zoom * 100.0).round() as u32
            )
        } else {
            format!("FerroPDF v{APP_VERSION}")
        };

        container(
            row![
                text(&self.status_message)
                    .size(12)
                    .color(Color::from_rgb8(150, 158, 172)),
                space::horizontal(),
                text(right_info)
                    .size(12)
                    .color(Color::from_rgb8(150, 158, 172)),
            ]
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fixed(26.0))
        .padding([3, 12])
        .center_y(Length::Fixed(26.0))
        .style(statusbar_style)
        .into()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_page_card<'a>(
    item: &'a RenderedPageItem,
    total_pages: usize,
    interactive: bool,
    edit_text_mode: bool,
    is_dragging: bool,
    show_forms: bool,
    page_annots: &[PageAnnotation],
    image_handles: &'a HashMap<u64, image::Handle>,
    text_blocks: &[EditableTextBlock],
    form_fields: &[DetectedFormField],
    form_values: &HashMap<String, String>,
    zoom: f32,
) -> Element<'a, Message> {
    let page_idx = item.page_index;
    let rot = item.rotation_deg;
    let w = item.display_width.max(1.0);
    let h = item.display_height.max(1.0);

    // Layer 0: Immutable PDF raster (never recreated during annotating -> zero white flash).
    let base_img = image(item.base_handle.clone())
        .width(Length::Fixed(w))
        .height(Length::Fixed(h));

    // Layer 1: Lightweight transparent ink & text-snapped highlight overlay (< 2 MiB sync upload).
    let overlay_img = image(item.overlay_handle.clone())
        .width(Length::Fixed(w))
        .height(Length::Fixed(h));

    let mut page_stack = stack![base_img, overlay_img]
        .width(Length::Fixed(w))
        .height(Length::Fixed(h));

    // When idle in an annotation/drawing tool, place the page capture UNDER the Note/Text cards
    // so clicking empty paper inserts/draws while clicking an existing card edits/moves/deletes it.
    if interactive && !is_dragging {
        let capture = mouse_area(space().width(Length::Fixed(w)).height(Length::Fixed(h)))
            .on_move(move |pt| Message::PageCursorMoved(page_idx, pt.x / w, pt.y / h))
            .on_press(Message::PageMouseDown(page_idx))
            .on_release(Message::PageMouseUp(page_idx));
        page_stack = page_stack.push(capture);
    }

    // Layer 2a: Editable, draggable, single-deletable TextBox and StickyNote widgets.
    for ann in page_annots {
        let ann_id = ann.id;
        match &ann.kind {
            AnnotationKind::TextBox {
                pos,
                text: txt,
                font_size_pt,
                color,
            } => {
                let (r, g, b) = color.rgb_u8();
                let vp = rotate_point(*pos, rot);
                let px_size = (font_size_pt * 1.25 * zoom).clamp(10.0, 56.0);
                let box_w = (165.0 * zoom).clamp(115.0, 320.0);

                let move_grip = mouse_area(grip_badge("⋮⋮", Color::from_rgb8(r, g, b)))
                    .on_press(Message::StartMoveAnnotation(page_idx, ann_id));
                let input = text_input("Scrivi testo...", txt)
                    .id(annot_input_id(ann_id))
                    .on_input(move |s| Message::AnnotationTextChanged(ann_id, s))
                    .size(px_size)
                    .padding([1.0, 4.0])
                    .width(Length::Fixed(box_w))
                    .style(move |_theme, status| textbox_input_style(status, r, g, b));
                let del_btn = small_delete_btn(ann_id, page_idx);

                let widget_row = row![move_grip, input, del_btn]
                    .spacing(2)
                    .align_y(Alignment::Center);

                page_stack = page_stack.push(
                    pin(widget_row)
                        .x((vp.x * w - 16.0).clamp(2.0, (w - box_w - 34.0).max(2.0)))
                        .y((vp.y * h - px_size * 0.7).clamp(2.0, (h - 28.0).max(2.0))),
                );
            }
            AnnotationKind::StickyNote {
                pos,
                text: note_text,
                color,
            } => {
                let (r, g, b) = color.rgb_u8();
                let vp = rotate_point(*pos, rot);
                let card_w = (190.0 * zoom).clamp(145.0, 280.0);

                let move_grip = mouse_area(grip_badge("⋮⋮ NOTA", Color::from_rgb8(r, g, b)))
                    .on_press(Message::StartMoveAnnotation(page_idx, ann_id));
                let del_btn = small_delete_btn(ann_id, page_idx);

                let header = row![move_grip, space::horizontal(), del_btn]
                    .spacing(4)
                    .align_y(Alignment::Center);

                let input = text_input("Scrivi nota...", note_text)
                    .id(annot_input_id(ann_id))
                    .on_input(move |s| Message::AnnotationTextChanged(ann_id, s))
                    .size(12)
                    .padding([3, 6])
                    .width(Length::Fill)
                    .style(note_input_style);

                let card = container(column![header, input].spacing(4))
                    .width(Length::Fixed(card_w))
                    .padding([5, 7])
                    .style(move |_theme| container::Style {
                        background: Some(Background::Color(Color::from_rgb8(255, 248, 196))),
                        border: Border {
                            color: Color::from_rgb8(r, g, b),
                            width: 1.5,
                            radius: 5.0.into(),
                        },
                        shadow: Shadow {
                            color: Color::from_rgba(0.0, 0.0, 0.0, 0.25),
                            offset: Vector::new(0.0, 2.0),
                            blur_radius: 6.0,
                        },
                        ..Default::default()
                    });

                page_stack = page_stack.push(
                    pin(card)
                        .x((vp.x * w).clamp(4.0, (w - card_w - 6.0).max(4.0)))
                        .y((vp.y * h).clamp(4.0, (h - 68.0).max(4.0))),
                );
            }
            AnnotationKind::Image {
                rect,
                rgba,
                width,
                height,
                ..
            } => {
                let vr = rotate_rect(*rect, rot);
                let x_px = (vr.x0 * w).clamp(0.0, (w - 24.0).max(0.0));
                let y_px = (vr.y0 * h).clamp(0.0, (h - 24.0).max(0.0));
                let iw = (vr.width() * w).max(28.0).min((w - x_px).max(28.0));
                let ih = (vr.height() * h).max(24.0).min((h - y_px).max(24.0));
                let handle = image_handles.get(&ann_id).cloned().unwrap_or_else(|| {
                    image::Handle::from_rgba(*width, *height, rgba.as_ref().clone())
                });

                let img_view = container(
                    image(handle)
                        .width(Length::Fixed(iw))
                        .height(Length::Fixed(ih)),
                )
                .style(|_theme| container::Style {
                    border: Border {
                        color: Color::from_rgba(0.18, 0.56, 0.96, 0.72),
                        width: 1.0,
                        radius: 2.0.into(),
                    },
                    ..Default::default()
                });

                let move_grip = mouse_area(grip_badge("⋮⋮", Color::from_rgb8(36, 114, 242)))
                    .on_press(Message::StartMoveAnnotation(page_idx, ann_id));
                let resize_grip = mouse_area(grip_badge("↔", Color::from_rgb8(36, 114, 242)))
                    .on_press(Message::StartResizeAnnotation(page_idx, ann_id));
                let del_btn = small_delete_btn(ann_id, page_idx);
                let controls = row![move_grip, resize_grip, del_btn].spacing(2);

                page_stack = page_stack.push(pin(img_view).x(x_px).y(y_px));
                page_stack = page_stack.push(
                    pin(controls)
                        .x(x_px.clamp(2.0, (w - 64.0).max(2.0)))
                        .y((y_px - 18.0).max(2.0)),
                );
            }
            AnnotationKind::TextReplace {
                rect,
                new_text,
                font_size_pt,
                color,
                ..
            } => {
                let (r, g, b) = color.rgb_u8();
                let vr = rotate_rect(*rect, rot);
                let x_px = (vr.x0 * w).clamp(2.0, (w - 30.0).max(2.0));
                let y_px = (vr.y0 * h).clamp(2.0, (h - 20.0).max(2.0));
                let box_w = (vr.width() * w).max(90.0).min((w - x_px - 36.0).max(90.0));
                let px_size = (font_size_pt * 1.2 * zoom).clamp(10.0, 44.0);

                let move_grip = mouse_area(grip_badge("⋮⋮", Color::from_rgb8(217, 83, 47)))
                    .on_press(Message::StartMoveAnnotation(page_idx, ann_id));
                let input = text_input("Modifica testo...", new_text)
                    .id(annot_input_id(ann_id))
                    .on_input(move |s| Message::AnnotationTextChanged(ann_id, s))
                    .size(px_size)
                    .padding([1.0, 4.0])
                    .width(Length::Fixed(box_w))
                    .style(move |_theme, status| textbox_input_style(status, r, g, b));
                let del_btn = small_delete_btn(ann_id, page_idx);

                let widget_row = row![move_grip, input, del_btn]
                    .spacing(2)
                    .align_y(Alignment::Center);
                page_stack = page_stack.push(pin(widget_row).x((x_px - 16.0).max(2.0)).y(y_px));
            }
            AnnotationKind::Redaction { rect } => {
                let vr = rotate_rect(*rect, rot);
                let del_btn = small_delete_btn(ann_id, page_idx);
                page_stack = page_stack.push(
                    pin(del_btn)
                        .x((vr.x1 * w - 18.0).clamp(2.0, (w - 22.0).max(2.0)))
                        .y((vr.y0 * h).clamp(2.0, (h - 20.0).max(2.0))),
                );
            }
            AnnotationKind::Highlight { .. } | AnnotationKind::Ink { .. } => {}
        }
    }

    // Layer 2a-bis: In M4 `EditText` mode, show clickable outlines on existing PDF text blocks.
    if edit_text_mode {
        for block in text_blocks {
            let already_replaced = page_annots.iter().any(|a| match a.kind {
                AnnotationKind::TextReplace { rect, .. } => rect.overlap_ratio(block.rect) > 0.5,
                _ => false,
            });
            if already_replaced {
                continue;
            }
            let vr = rotate_rect(block.rect, rot);
            let x_px = (vr.x0 * w).clamp(0.0, (w - 16.0).max(0.0));
            let y_px = (vr.y0 * h).clamp(0.0, (h - 12.0).max(0.0));
            let bw = (vr.width() * w).max(18.0).min((w - x_px).max(18.0));
            let bh = (vr.height() * h).max(12.0).min((h - y_px).max(12.0));
            let block_id = block.id.clone();

            let hit_btn = button(space().width(Length::Fixed(bw)).height(Length::Fixed(bh)))
                .padding(0)
                .style(|_theme, status| {
                    let hovered = matches!(status, button::Status::Hovered);
                    button::Style {
                        background: Some(Background::Color(if hovered {
                            Color::from_rgba(0.95, 0.55, 0.16, 0.24)
                        } else {
                            Color::from_rgba(0.95, 0.55, 0.16, 0.07)
                        })),
                        border: Border {
                            color: Color::from_rgba(
                                0.88,
                                0.42,
                                0.14,
                                if hovered { 0.90 } else { 0.42 },
                            ),
                            width: if hovered { 1.4 } else { 0.8 },
                            radius: 2.0.into(),
                        },
                        ..Default::default()
                    }
                })
                .on_press(Message::StartEditTextBlock(page_idx, block_id));

            page_stack = page_stack.push(pin(hit_btn).x(x_px).y(y_px));
        }
    }

    // Layer 2b: Interactive form field inputs — auto-aligned, draggable (⋮⋮) & resizable (↔).
    if show_forms {
        for field in form_fields {
            let vr = rotate_rect(field.rect, rot);
            let x_px = (vr.x0 * w).clamp(0.0, (w - 16.0).max(0.0));
            let y_px = (vr.y0 * h).clamp(0.0, (h - 16.0).max(0.0));
            let fw = (vr.width() * w).max(20.0).min((w - x_px).max(20.0));
            let fh = (vr.height() * h).max(16.0).min((h - y_px).max(16.0));
            let current_val = form_values
                .get(&field.id)
                .map(String::as_str)
                .unwrap_or(field.initial_value.as_str());

            match field.kind {
                FormFieldKind::Text => {
                    let id_input = field.id.clone();
                    let id_move = field.id.clone();
                    let id_resize = field.id.clone();
                    let font_px = (fh * 0.68).clamp(10.0, 17.0);
                    let grip_accent = Color::from_rgb8(36, 114, 242);

                    let move_grip = mouse_area(grip_badge("⋮⋮", grip_accent))
                        .on_press(Message::StartMoveFormField(page_idx, id_move));
                    let input = text_input(&field.label, current_val)
                        .on_input(move |s| Message::FormFieldChanged(id_input.clone(), s))
                        .size(font_px)
                        .padding([1.0, 4.0])
                        .width(Length::Fixed(fw))
                        .style(form_input_style);
                    let resize_grip = mouse_area(grip_badge("↔", grip_accent))
                        .on_press(Message::StartResizeFormField(page_idx, id_resize));

                    let field_row = row![move_grip, input, resize_grip]
                        .spacing(1)
                        .align_y(Alignment::Center);

                    page_stack = page_stack.push(pin(field_row).x((x_px - 15.0).max(0.0)).y(y_px));
                }
                FormFieldKind::Checkbox => {
                    let checked = matches!(current_val, "true" | "Yes" | "1" | "X");
                    let id_toggle = field.id.clone();
                    let id_move = field.id.clone();
                    let side = fw.max(fh).clamp(16.0, 26.0);

                    let move_grip = mouse_area(grip_badge("⋮⋮", Color::from_rgb8(36, 114, 242)))
                        .on_press(Message::StartMoveFormField(page_idx, id_move));
                    let cb = button(
                        container(
                            text(if checked { "✓" } else { "" })
                                .size((side * 0.72).clamp(11.0, 18.0))
                                .color(Color::from_rgb8(24, 92, 204)),
                        )
                        .center_x(Length::Fill)
                        .center_y(Length::Fill),
                    )
                    .width(Length::Fixed(side))
                    .height(Length::Fixed(side))
                    .padding(0)
                    .style(move |_theme, status| form_checkbox_style(status, checked))
                    .on_press(Message::FormCheckboxToggled(id_toggle));

                    let cb_row = row![move_grip, cb].spacing(1).align_y(Alignment::Center);

                    page_stack = page_stack.push(pin(cb_row).x((x_px - 15.0).max(0.0)).y(y_px));
                }
            }
        }
    }

    // Active drag capture stays on top so ink/highlight/move/resize never drops out mid-stroke.
    if is_dragging {
        let drag_capture = mouse_area(space().width(Length::Fixed(w)).height(Length::Fixed(h)))
            .on_move(move |pt| Message::PageCursorMoved(page_idx, pt.x / w, pt.y / h))
            .on_press(Message::PageMouseDown(page_idx))
            .on_release(Message::PageMouseUp(page_idx));
        page_stack = page_stack.push(drag_capture);
    }

    // Passive cursor tracker wrapping page_stack so last_cursor_norm is always fresh before any click.
    let tracked_stack = mouse_area(page_stack)
        .on_move(move |pt| Message::PageCursorMoved(page_idx, pt.x / w, pt.y / h));

    let page_sheet = container(tracked_stack).padding(2).style(paper_sheet_style);

    let page_badge = text(format!("Pagina {} di {total_pages}", item.page_index + 1))
        .size(11)
        .color(Color::from_rgb8(130, 138, 152));

    column![page_sheet, page_badge]
        .spacing(6)
        .align_x(Alignment::Center)
        .into()
}

fn overlay_dimensions(base: &RenderedBitmap) -> (u32, u32) {
    let bw = base.width.max(1) as f32;
    let bh = base.height.max(1) as f32;
    let pixels = bw * bh;
    let scale = if pixels > MAX_OVERLAY_PIXELS {
        (MAX_OVERLAY_PIXELS / pixels).sqrt()
    } else {
        1.0
    };
    let w = (bw * scale).floor().clamp(64.0, 960.0) as u32;
    let h = (bh * scale).floor().clamp(64.0, 1400.0) as u32;
    (w, h)
}

fn annot_input_id(id: u64) -> iced::widget::Id {
    iced::widget::Id::from(format!("annot_input_{id}"))
}

fn unrotate_rect(vr: NormalizedRect, rot_deg: u16) -> NormalizedRect {
    let p0 = unrotate_point(NormalizedPoint::clamped(vr.x0, vr.y0), rot_deg);
    let p1 = unrotate_point(NormalizedPoint::clamped(vr.x1, vr.y1), rot_deg);
    NormalizedRect::from_points(p0, p1)
}

fn grip_badge<'a>(label: &'a str, accent: Color) -> Element<'a, Message> {
    container(text(label).size(9).color(Color::WHITE))
        .padding([2, 3])
        .style(move |_theme| container::Style {
            background: Some(Background::Color(Color::from_rgba(
                accent.r, accent.g, accent.b, 0.85,
            ))),
            border: Border {
                color: Color::from_rgba(1.0, 1.0, 1.0, 0.35),
                width: 0.8,
                radius: 3.0.into(),
            },
            ..Default::default()
        })
        .into()
}

fn small_delete_btn<'a>(ann_id: u64, page_idx: usize) -> Element<'a, Message> {
    button(text("✕").size(10).color(Color::WHITE))
        .padding([1, 5])
        .style(|_theme, status| button::Style {
            background: Some(Background::Color(
                if matches!(status, button::Status::Hovered) {
                    Color::from_rgb8(210, 48, 48)
                } else {
                    Color::from_rgba(0.55, 0.16, 0.16, 0.88)
                },
            )),
            text_color: Color::WHITE,
            border: Border {
                color: Color::from_rgba(1.0, 1.0, 1.0, 0.25),
                width: 0.8,
                radius: 3.0.into(),
            },
            ..Default::default()
        })
        .on_press(Message::RemoveSingleAnnotation(ann_id, page_idx))
        .into()
}

fn note_input_style(_theme: &Theme, status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: Background::Color(if focused {
            Color::from_rgba(1.0, 1.0, 1.0, 0.85)
        } else {
            Color::from_rgba(1.0, 0.99, 0.88, 0.65)
        }),
        border: Border {
            color: Color::from_rgba(0.60, 0.50, 0.12, if focused { 0.75 } else { 0.30 }),
            width: 1.0,
            radius: 3.0.into(),
        },
        icon: Color::from_rgb8(40, 44, 52),
        placeholder: Color::from_rgba(0.35, 0.32, 0.20, 0.65),
        value: Color::from_rgb8(28, 32, 40),
        selection: Color::from_rgba(0.20, 0.52, 0.98, 0.28),
    }
}

fn textbox_input_style(status: text_input::Status, r: u8, g: u8, b: u8) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    let hovered = matches!(status, text_input::Status::Hovered);
    text_input::Style {
        background: Background::Color(if focused {
            Color::from_rgba(1.0, 1.0, 1.0, 0.88)
        } else if hovered {
            Color::from_rgba(1.0, 1.0, 1.0, 0.55)
        } else {
            Color::TRANSPARENT
        }),
        border: Border {
            color: Color::from_rgba(
                f32::from(r) / 255.0,
                f32::from(g) / 255.0,
                f32::from(b) / 255.0,
                if focused {
                    0.90
                } else if hovered {
                    0.55
                } else {
                    0.22
                },
            ),
            width: if focused { 1.4 } else { 0.8 },
            radius: 2.0.into(),
        },
        icon: Color::from_rgb8(r, g, b),
        placeholder: Color::from_rgba(
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
            0.55,
        ),
        value: Color::from_rgb8(r, g, b),
        selection: Color::from_rgba(0.20, 0.52, 0.98, 0.28),
    }
}

fn rotate_point(pt: NormalizedPoint, rot_deg: u16) -> NormalizedPoint {
    match rot_deg % 360 {
        90 => NormalizedPoint::clamped(1.0 - pt.y, pt.x),
        180 => NormalizedPoint::clamped(1.0 - pt.x, 1.0 - pt.y),
        270 => NormalizedPoint::clamped(pt.y, 1.0 - pt.x),
        _ => pt,
    }
}

fn unrotate_point(pt: NormalizedPoint, rot_deg: u16) -> NormalizedPoint {
    match rot_deg % 360 {
        90 => NormalizedPoint::clamped(pt.y, 1.0 - pt.x),
        180 => NormalizedPoint::clamped(1.0 - pt.x, 1.0 - pt.y),
        270 => NormalizedPoint::clamped(1.0 - pt.y, pt.x),
        _ => pt,
    }
}

fn rotate_rect(r: NormalizedRect, rot_deg: u16) -> NormalizedRect {
    let p0 = rotate_point(NormalizedPoint::clamped(r.x0, r.y0), rot_deg);
    let p1 = rotate_point(NormalizedPoint::clamped(r.x1, r.y1), rot_deg);
    NormalizedRect::from_points(p0, p1)
}

fn map_kind_for_rotation(kind: &AnnotationKind, rot_deg: u16) -> AnnotationKind {
    if rot_deg.is_multiple_of(360) {
        return kind.clone();
    }
    match kind {
        AnnotationKind::Ink {
            points,
            color,
            thickness_pt,
        } => AnnotationKind::Ink {
            points: points.iter().map(|&p| rotate_point(p, rot_deg)).collect(),
            color: *color,
            thickness_pt: *thickness_pt,
        },
        AnnotationKind::Highlight { rects, color } => AnnotationKind::Highlight {
            rects: rects.iter().map(|&r| rotate_rect(r, rot_deg)).collect(),
            color: *color,
        },
        AnnotationKind::StickyNote { pos, text, color } => AnnotationKind::StickyNote {
            pos: rotate_point(*pos, rot_deg),
            text: text.clone(),
            color: *color,
        },
        AnnotationKind::TextBox {
            pos,
            text,
            font_size_pt,
            color,
        } => AnnotationKind::TextBox {
            pos: rotate_point(*pos, rot_deg),
            text: text.clone(),
            font_size_pt: *font_size_pt,
            color: *color,
        },
        AnnotationKind::Image {
            rect,
            rgba,
            width,
            height,
            raw_bytes,
            format_ext,
        } => AnnotationKind::Image {
            rect: rotate_rect(*rect, rot_deg),
            rgba: Arc::clone(rgba),
            width: *width,
            height: *height,
            raw_bytes: Arc::clone(raw_bytes),
            format_ext: format_ext.clone(),
        },
        AnnotationKind::TextReplace {
            rect,
            original_text,
            new_text,
            font_size_pt,
            color,
        } => AnnotationKind::TextReplace {
            rect: rotate_rect(*rect, rot_deg),
            original_text: original_text.clone(),
            new_text: new_text.clone(),
            font_size_pt: *font_size_pt,
            color: *color,
        },
        AnnotationKind::Redaction { rect } => AnnotationKind::Redaction {
            rect: rotate_rect(*rect, rot_deg),
        },
    }
}

fn workspace_scroll_id() -> iced::widget::Id {
    iced::widget::Id::new("workspace_pdf_scroll")
}

fn search_input_id() -> iced::widget::Id {
    iced::widget::Id::new("search_bar_input")
}

/// Maps standard `Ctrl` (or `Cmd` on macOS) keyboard shortcuts to UI messages.
/// Handles both Italian and US layouts as well as Numpad `+` / `-` / `0`.
fn map_command_shortcut(
    key: &iced::keyboard::Key,
    modified_key: &iced::keyboard::Key,
    physical_key: iced::keyboard::key::Physical,
) -> Option<Message> {
    use iced::keyboard::Key;
    use iced::keyboard::key::{Code, Physical};

    if matches!(physical_key, Physical::Code(Code::NumpadAdd)) {
        return Some(Message::ZoomIn);
    }
    if matches!(physical_key, Physical::Code(Code::NumpadSubtract)) {
        return Some(Message::ZoomOut);
    }
    if matches!(physical_key, Physical::Code(Code::Numpad0)) {
        return Some(Message::ZoomReset);
    }

    for k in [modified_key, key] {
        if let Key::Character(c) = k {
            match c.as_str() {
                "+" | "=" => return Some(Message::ZoomIn),
                "-" | "_" => return Some(Message::ZoomOut),
                "0" => return Some(Message::ZoomReset),
                "f" | "F" => return Some(Message::OpenSearchBar),
                _ => {}
            }
        }
    }

    None
}

fn collect_search_highlights_for_page(
    search_page_rects: &HashMap<usize, Vec<Vec<NormalizedRect>>>,
    search_occurrences: &[(usize, usize)],
    active_match_idx: usize,
    page_index: usize,
    rot_deg: u16,
) -> Vec<(NormalizedRect, bool)> {
    let Some(page_occurrences) = search_page_rects.get(&page_index) else {
        return Vec::new();
    };
    let active_occ_on_page = search_occurrences
        .get(active_match_idx)
        .filter(|(p, _)| *p == page_index)
        .map(|(_, occ_idx)| *occ_idx);

    let mut out = Vec::new();
    for (occ_idx, rects) in page_occurrences.iter().enumerate() {
        let is_active = active_occ_on_page == Some(occ_idx);
        for &r in rects {
            out.push((rotate_rect(r, rot_deg), is_active));
        }
    }
    out
}

fn color_pill_btn<'a>(color: AnnotationColor, selected: bool) -> Element<'a, Message> {
    let (r, g, b) = color.rgb_u8();
    let label = if selected {
        format!("● {}", color.label())
    } else {
        color.label().to_owned()
    };

    button(text(label).size(12).color(Color::from_rgb8(236, 240, 246)))
        .padding([4, 9])
        .style(move |_theme, status| {
            let is_black = color == AnnotationColor::Black;
            let bg = if selected {
                if is_black {
                    Color::from_rgb8(14, 16, 22)
                } else {
                    Color::from_rgb8(
                        (r / 2).saturating_add(25),
                        (g / 2).saturating_add(25),
                        (b / 2).saturating_add(25),
                    )
                }
            } else if matches!(status, button::Status::Hovered) {
                Color::from_rgb8(46, 54, 68)
            } else {
                Color::from_rgb8(30, 36, 46)
            };
            let border_color = if is_black {
                if selected {
                    Color::from_rgb8(198, 206, 220)
                } else {
                    Color::from_rgb8(116, 126, 144)
                }
            } else {
                Color::from_rgb8(r, g, b)
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: Color::from_rgb8(238, 242, 248),
                border: Border {
                    color: border_color,
                    width: if selected { 2.0 } else { 1.1 },
                    radius: 5.0.into(),
                },
                ..Default::default()
            }
        })
        .on_press(Message::SelectColor(color))
        .into()
}

fn form_input_style(_theme: &Theme, status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: Background::Color(if focused {
            Color::from_rgba(0.92, 0.96, 1.0, 0.92)
        } else {
            Color::from_rgba(0.20, 0.52, 0.98, 0.12)
        }),
        border: Border {
            color: if focused {
                Color::from_rgb8(36, 114, 242)
            } else {
                Color::from_rgba(0.20, 0.52, 0.98, 0.55)
            },
            width: if focused { 1.5 } else { 1.0 },
            radius: 2.0.into(),
        },
        icon: Color::from_rgb8(36, 114, 242),
        placeholder: Color::from_rgba(0.18, 0.36, 0.65, 0.55),
        value: Color::from_rgb8(18, 24, 34),
        selection: Color::from_rgba(0.20, 0.52, 0.98, 0.30),
    }
}

fn form_checkbox_style(status: button::Status, checked: bool) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered);
    button::Style {
        background: Some(Background::Color(if checked {
            Color::from_rgba(0.86, 0.93, 1.0, 0.90)
        } else if hovered {
            Color::from_rgba(0.20, 0.52, 0.98, 0.22)
        } else {
            Color::from_rgba(0.20, 0.52, 0.98, 0.10)
        })),
        text_color: Color::from_rgb8(24, 92, 204),
        border: Border {
            color: Color::from_rgba(0.20, 0.52, 0.98, 0.75),
            width: 1.2,
            radius: 2.0.into(),
        },
        ..Default::default()
    }
}

/// Loads the 64x64 RGBA window/taskbar icon embedded at compile time from `assets/icons/app_64x64.rgba`.
fn build_window_icon() -> Option<window::Icon> {
    const ICON_RGBA: &[u8] = include_bytes!("../../../assets/icons/app_64x64.rgba");
    window::icon::from_rgba(ICON_RGBA.to_vec(), 64, 64).ok()
}

fn prop_row<'a>(label: &'a str, val: &str) -> Element<'a, Message> {
    column![
        text(label).size(11).color(Color::from_rgb8(125, 134, 148)),
        text(val.to_owned())
            .size(13)
            .color(Color::from_rgb8(220, 225, 234)),
    ]
    .spacing(2)
    .into()
}

fn divider<'a>() -> Element<'a, Message> {
    container(space::horizontal())
        .width(Length::Fixed(1.0))
        .height(Length::Fixed(18.0))
        .style(|_theme: &Theme| container::Style {
            background: Some(Background::Color(Color::from_rgb8(48, 54, 66))),
            ..Default::default()
        })
        .into()
}

fn toolbar_btn<'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
    accent: bool,
) -> Element<'a, Message> {
    let mut b = button(text(label).size(13).color(Color::from_rgb8(232, 236, 242)))
        .padding([5, 11])
        .style(move |theme, status| toolbar_button_style(theme, status, accent));

    if let Some(msg) = on_press {
        b = b.on_press(msg);
    }
    b.into()
}

fn toolbar_button_style(_theme: &Theme, status: button::Status, accent: bool) -> button::Style {
    let base_bg = if accent {
        Color::from_rgb8(198, 72, 38)
    } else {
        Color::from_rgb8(36, 42, 52)
    };

    let bg = match status {
        button::Status::Hovered => {
            if accent {
                Color::from_rgb8(218, 84, 48)
            } else {
                Color::from_rgb8(50, 58, 72)
            }
        }
        button::Status::Pressed => Color::from_rgb8(28, 33, 42),
        button::Status::Disabled => Color::from_rgb8(25, 29, 36),
        button::Status::Active => base_bg,
    };

    let text_color = if matches!(status, button::Status::Disabled) {
        Color::from_rgb8(90, 96, 108)
    } else {
        Color::from_rgb8(235, 239, 245)
    };

    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: if accent {
                Color::from_rgb8(224, 96, 60)
            } else {
                Color::from_rgb8(54, 62, 76)
            },
            width: 1.0,
            radius: 5.0.into(),
        },
        ..Default::default()
    }
}

fn sidebar_item_style(_theme: &Theme, status: button::Status, is_active: bool) -> button::Style {
    let bg = if is_active {
        Color::from_rgb8(44, 52, 66)
    } else if matches!(status, button::Status::Hovered) {
        Color::from_rgb8(34, 40, 50)
    } else {
        Color::from_rgb8(24, 29, 37)
    };

    button::Style {
        background: Some(Background::Color(bg)),
        text_color: Color::from_rgb8(225, 230, 238),
        border: Border {
            color: if is_active {
                Color::from_rgb8(217, 83, 47)
            } else {
                Color::from_rgb8(42, 49, 60)
            },
            width: if is_active { 1.5 } else { 1.0 },
            radius: 6.0.into(),
        },
        ..Default::default()
    }
}

fn toolbar_container_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgb8(22, 26, 33))),
        border: Border {
            color: Color::from_rgb8(40, 46, 56),
            width: 1.0,
            radius: 0.0.into(),
        },
        ..Default::default()
    }
}

fn searchbar_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgb8(18, 22, 29))),
        border: Border {
            color: Color::from_rgb8(44, 52, 64),
            width: 1.0,
            radius: 0.0.into(),
        },
        ..Default::default()
    }
}

fn side_panel_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgb8(20, 24, 31))),
        border: Border {
            color: Color::from_rgb8(38, 44, 54),
            width: 1.0,
            radius: 0.0.into(),
        },
        ..Default::default()
    }
}

fn statusbar_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgb8(18, 22, 28))),
        border: Border {
            color: Color::from_rgb8(36, 42, 52),
            width: 1.0,
            radius: 0.0.into(),
        },
        ..Default::default()
    }
}

fn canvas_backdrop_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgb8(28, 32, 39))),
        ..Default::default()
    }
}

fn paper_sheet_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::WHITE)),
        border: Border {
            color: Color::from_rgb8(18, 20, 24),
            width: 1.0,
            radius: 2.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 14.0,
        },
        ..Default::default()
    }
}

fn welcome_card_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgb8(22, 26, 33))),
        border: Border {
            color: Color::from_rgb8(46, 54, 66),
            width: 1.0,
            radius: 10.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.35),
            offset: Vector::new(0.0, 6.0),
            blur_radius: 20.0,
        },
        ..Default::default()
    }
}
