//! FerroPDF v1.0.0 desktop application built on Iced 0.14 (`wgpu` + `tiny-skia` fallback).
//!
//! Designed with a document-first layout: the PDF canvas occupies almost the entire
//! window, with a compact 44px top toolbar, collapsible search bar, and optional side panels.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::Arc;

use ferropdf_core::command::RotateViewCommand;
use ferropdf_core::{CommandHistory, DocumentSession, PageCache, PageDimension, ViewMode};
use ferropdf_render::PdfiumBackend;
use ferropdf_struct::{create_sample_pdf, extract_pages, inspect_pdf, merge_pdfs, rotate_pages};
use iced::widget::{button, column, container, image, row, scrollable, space, text, text_input};
use iced::{
    Alignment, Background, Border, Color, Element, Length, Shadow, Size, Task, Theme, Vector,
    window,
};

/// Maximum number of pages rendered simultaneously in continuous scroll mode
/// to keep responsiveness instantaneous on large documents.
const MAX_CONTINUOUS_RENDER_PAGES: usize = 25;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn main() -> iced::Result {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    iced::application(FerroPdfApp::new, FerroPdfApp::update, FerroPdfApp::view)
        .title(FerroPdfApp::title)
        .theme(FerroPdfApp::theme)
        .window(window::Settings {
            size: Size::new(1320.0, 880.0),
            icon: build_window_icon(),
            ..Default::default()
        })
        .centered()
        .run()
}

struct RenderedPageItem {
    page_index: usize,
    handle: image::Handle,
    display_width: f32,
}

#[derive(Debug, Clone)]
struct SearchMatch {
    page_index: usize,
    occurrences_on_page: usize,
}

struct FerroPdfApp {
    backend: Option<PdfiumBackend>,
    session: Option<DocumentSession>,
    history: CommandHistory,
    rendered_pages: Vec<RenderedPageItem>,
    thumbnails: Vec<(usize, image::Handle)>,
    status_message: String,
    show_pages_sidebar: bool,
    show_inspector: bool,
    show_search_bar: bool,
    search_query: String,
    search_matches: Vec<SearchMatch>,
    active_match_idx: usize,
    next_doc_id: u64,
}

#[derive(Debug, Clone)]
enum Message {
    OpenFileDialog,
    CreateAndOpenSample,
    FileSelected(Option<PathBuf>),
    PrevPage,
    NextPage,
    SelectPage(usize),
    CycleViewMode,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    RotateLeft,
    RotateRight,
    Undo,
    Redo,
    TogglePagesSidebar,
    ToggleInspector,
    ToggleSearchBar,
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
        let cache = Arc::new(PageCache::new(256 * 1024 * 1024));
        let backend = PdfiumBackend::bind_default(cache).ok();
        let status_message = if backend.is_some() {
            format!("FerroPDF v{APP_VERSION} — Pronto. Apri un documento PDF.")
        } else {
            "PDFium non rilevato: posiziona pdfium.dll in assets/bin/.".to_owned()
        };

        (
            Self {
                backend,
                session: None,
                history: CommandHistory::new(),
                rendered_pages: Vec::new(),
                thumbnails: Vec::new(),
                status_message,
                show_pages_sidebar: false,
                show_inspector: false,
                show_search_bar: false,
                search_query: String::new(),
                search_matches: Vec::new(),
                active_match_idx: 0,
                next_doc_id: 1,
            },
            Task::none(),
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
                format!("{name} — FerroPDF v{APP_VERSION}")
            }
            None => format!("FerroPDF v{APP_VERSION}"),
        }
    }

    fn theme(&self) -> Theme {
        Theme::Dark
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
            Message::PrevPage => {
                if let Some(session) = &mut self.session
                    && session.current_page > 0
                {
                    let prev = session.current_page - 1;
                    let _ = session.set_current_page(prev);
                    self.refresh_active_render();
                }
            }
            Message::NextPage => {
                if let Some(session) = &mut self.session
                    && session.current_page + 1 < session.page_count()
                {
                    let next = session.current_page + 1;
                    let _ = session.set_current_page(next);
                    self.refresh_active_render();
                }
            }
            Message::SelectPage(idx) => {
                if let Some(session) = &mut self.session
                    && session.set_current_page(idx).is_ok()
                {
                    self.refresh_active_render();
                }
            }
            Message::CycleViewMode => {
                if let Some(session) = &mut self.session {
                    session.view_mode = match session.view_mode {
                        ViewMode::ContinuousScroll => ViewMode::TwoPage,
                        ViewMode::TwoPage => ViewMode::SinglePage,
                        ViewMode::SinglePage => ViewMode::ContinuousScroll,
                    };
                    self.refresh_active_render();
                }
            }
            Message::ZoomIn => {
                if let Some(session) = &mut self.session {
                    let next = (session.zoom * 1.2).min(DocumentSession::MAX_ZOOM);
                    let _ = session.set_zoom(next);
                    self.refresh_active_render();
                }
            }
            Message::ZoomOut => {
                if let Some(session) = &mut self.session {
                    let next = (session.zoom / 1.2).max(DocumentSession::MIN_ZOOM);
                    let _ = session.set_zoom(next);
                    self.refresh_active_render();
                }
            }
            Message::ZoomReset => {
                if let Some(session) = &mut self.session {
                    let _ = session.set_zoom(1.0);
                    self.refresh_active_render();
                }
            }
            Message::RotateLeft => self.apply_rotate(-90),
            Message::RotateRight => self.apply_rotate(90),
            Message::Undo => {
                if let Some(session) = &mut self.session
                    && let Ok(true) = self.history.undo(session)
                {
                    self.status_message = "Operazione annullata.".to_owned();
                    self.refresh_active_render();
                }
            }
            Message::Redo => {
                if let Some(session) = &mut self.session
                    && let Ok(true) = self.history.redo(session)
                {
                    self.status_message = "Operazione ripristinata.".to_owned();
                    self.refresh_active_render();
                }
            }
            Message::TogglePagesSidebar => {
                self.show_pages_sidebar = !self.show_pages_sidebar;
                if self.show_pages_sidebar && self.thumbnails.is_empty() {
                    self.refresh_thumbnails();
                }
            }
            Message::ToggleInspector => {
                self.show_inspector = !self.show_inspector;
            }
            Message::ToggleSearchBar => {
                self.show_search_bar = !self.show_search_bar;
            }
            Message::SearchQueryChanged(q) => {
                self.search_query = q;
            }
            Message::ExecuteSearch => {
                self.run_search();
            }
            Message::NextSearchMatch => {
                if !self.search_matches.is_empty() {
                    self.active_match_idx = (self.active_match_idx + 1) % self.search_matches.len();
                    let target_page = self.search_matches[self.active_match_idx].page_index;
                    if let Some(session) = &mut self.session {
                        let _ = session.set_current_page(target_page);
                    }
                    self.refresh_active_render();
                }
            }
            Message::PrevSearchMatch => {
                if !self.search_matches.is_empty() {
                    self.active_match_idx = if self.active_match_idx == 0 {
                        self.search_matches.len() - 1
                    } else {
                        self.active_match_idx - 1
                    };
                    let target_page = self.search_matches[self.active_match_idx].page_index;
                    if let Some(session) = &mut self.session {
                        let _ = session.set_current_page(target_page);
                    }
                    self.refresh_active_render();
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

    fn run_search(&mut self) {
        self.search_matches.clear();
        self.active_match_idx = 0;

        let needle = self.search_query.trim().to_lowercase();
        if needle.is_empty() {
            return;
        }

        let (Some(session), Some(backend)) = (&mut self.session, &self.backend) else {
            return;
        };

        let mut total_hits = 0_usize;
        for idx in 0..session.page_count() {
            if let Ok(page_text) = backend.extract_page_text(&session.path, idx) {
                let count = page_text.to_lowercase().matches(&needle).count();
                if count > 0 {
                    total_hits += count;
                    self.search_matches.push(SearchMatch {
                        page_index: idx,
                        occurrences_on_page: count,
                    });
                }
            }
        }

        if let Some(first) = self.search_matches.first() {
            let target = first.page_index;
            let _ = session.set_current_page(target);
            self.status_message = format!(
                "Trovate {total_hits} occorrenze in {} pagine.",
                self.search_matches.len()
            );
            self.refresh_active_render();
        } else {
            self.status_message = format!("Nessun risultato per \"{}\".", self.search_query);
        }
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
        let doc_id = self.next_doc_id;
        self.next_doc_id += 1;
        self.thumbnails.clear();
        self.search_matches.clear();

        if let Some(backend) = &self.backend {
            match backend.inspect_document(&path, None) {
                Ok(info) => {
                    let count = info.pages.len();
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("documento.pdf");
                    self.session = Some(DocumentSession::new(
                        doc_id,
                        path.clone(),
                        info.metadata,
                        info.pages,
                    ));
                    self.history = CommandHistory::new();
                    self.status_message = format!("{name} — {count} pagine");
                    self.refresh_active_render();
                    if self.show_pages_sidebar {
                        self.refresh_thumbnails();
                    }
                    return;
                }
                Err(err) => {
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
                self.session = Some(DocumentSession::new(doc_id, path, info.metadata, pages));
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

        let mut thumbs = Vec::new();
        let limit = session.page_count().min(40);
        for idx in 0..limit {
            let rot = session.page_rotation(idx).unwrap_or(0);
            if let Ok(bm) = backend.render_page(session.id, &session.path, idx, 160, rot) {
                let handle =
                    image::Handle::from_rgba(bm.width, bm.height, bm.rgba.as_ref().clone());
                thumbs.push((idx, handle));
            }
        }
        self.thumbnails = thumbs;
    }

    fn refresh_active_render(&mut self) {
        let (Some(session), Some(backend)) = (&self.session, &self.backend) else {
            self.rendered_pages.clear();
            return;
        };

        let indices: Vec<usize> = match session.view_mode {
            ViewMode::SinglePage => vec![session.current_page],
            ViewMode::TwoPage | ViewMode::ContinuousScroll => {
                let total = session.page_count();
                let start = session.current_page.saturating_sub(2);
                let end = (start + MAX_CONTINUOUS_RENDER_PAGES).min(total);
                (start..end).collect()
            }
        };

        let scale_mult = if session.view_mode == ViewMode::TwoPage {
            0.82
        } else {
            1.28
        };

        let mut items = Vec::with_capacity(indices.len());
        for page_idx in indices {
            let rot = session.page_rotation(page_idx).unwrap_or(0);
            let dims = session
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
                (effective_width_pt * scale_mult * session.zoom).clamp(200.0, 2600.0);
            let render_px_width = ((display_width * 1.5).round() as u32).clamp(320, 3840);

            match backend.render_page(session.id, &session.path, page_idx, render_px_width, rot) {
                Ok(bitmap) => {
                    let handle = image::Handle::from_rgba(
                        bitmap.width,
                        bitmap.height,
                        bitmap.rgba.as_ref().clone(),
                    );
                    items.push(RenderedPageItem {
                        page_index: page_idx,
                        handle,
                        display_width,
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

        if self.show_search_bar && self.session.is_some() {
            root = root.push(self.view_search_bar());
        }

        root = root.push(self.view_workspace()).push(self.view_statusbar());
        root.into()
    }

    fn view_toolbar(&self) -> Element<'_, Message> {
        let mut left = row![
            toolbar_btn("Apri PDF", Some(Message::OpenFileDialog), true),
            toolbar_btn("Demo", Some(Message::CreateAndOpenSample), false),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        if self.session.is_some() {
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
                ));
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
        if self.session.is_some() {
            right = right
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

    fn view_search_bar(&self) -> Element<'_, Message> {
        let match_info = if self.search_matches.is_empty() {
            "Nessuna corrispondenza attiva".to_owned()
        } else {
            let m = &self.search_matches[self.active_match_idx];
            format!(
                " Pagina {} ({}/{} pag. trovate, {} occorrenze qui) ",
                m.page_index + 1,
                self.active_match_idx + 1,
                self.search_matches.len(),
                m.occurrences_on_page
            )
        };

        let has_matches = !self.search_matches.is_empty();
        let bar = row![
            text("Trova nel PDF:")
                .size(13)
                .color(Color::from_rgb8(180, 188, 202)),
            text_input("Inserisci testo e premi Invio...", &self.search_query)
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
                        pair_row = pair_row.push(render_page_card(item, session.page_count()));
                    }
                    pages_col = pages_col.push(pair_row);
                }
            } else {
                for item in &self.rendered_pages {
                    pages_col = pages_col.push(render_page_card(item, session.page_count()));
                }
            }

            scrollable(pages_col)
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
            divider(),
            text("AZIONI RAPIDE PDF")
                .size(11)
                .color(Color::from_rgb8(140, 148, 164)),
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
                "Pagina {} di {}   •   Zoom {}%   •   v{APP_VERSION}",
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

fn render_page_card(item: &RenderedPageItem, total_pages: usize) -> Element<'_, Message> {
    let page_sheet = container(image(item.handle.clone()).width(Length::Fixed(item.display_width)))
        .padding(2)
        .style(paper_sheet_style);

    let page_badge = text(format!("Pagina {} di {total_pages}", item.page_index + 1))
        .size(11)
        .color(Color::from_rgb8(130, 138, 152));

    column![page_sheet, page_badge]
        .spacing(6)
        .align_x(Alignment::Center)
        .into()
}

/// Builds the 64x64 RGBA window/taskbar icon programmatically so it requires zero external file I/O.
fn build_window_icon() -> Option<window::Icon> {
    let size = 64_u32;
    let mut buf = vec![0_u8; (size * size * 4) as usize];

    for y in 0..size {
        for x in 0..size {
            let nx = (x as f32 + 0.5) / size as f32;
            let ny = (y as f32 + 0.5) / size as f32;
            let dx = (nx - 0.5).abs() * 2.0;
            let dy = (ny - 0.5).abs() * 2.0;
            let dist = (dx.powi(4) + dy.powi(4)).powf(0.25);

            if dist > 0.94 {
                continue;
            }

            let (mut r, mut g, mut b) = if dist > 0.86 {
                (217_u8, 83_u8, 47_u8)
            } else {
                (20_u8, 25_u8, 34_u8)
            };

            if (0.24..=0.76).contains(&nx) && (0.16..=0.84).contains(&ny) {
                if (nx - 0.58) > (ny - 0.16) {
                    // Fold cut
                } else if nx >= 0.58 && ny <= 0.34 {
                    (r, g, b) = (242, 132, 92);
                } else {
                    (r, g, b) = (217, 83, 47);
                    let in_top_bar = (0.32..=0.66).contains(&nx) && (0.42..=0.48).contains(&ny);
                    let in_mid_bar = (0.32..=0.60).contains(&nx) && (0.55..=0.61).contains(&ny);
                    let in_bot_bar = (0.32..=0.52).contains(&nx) && (0.68..=0.74).contains(&ny);
                    let in_stem = (0.32..=0.39).contains(&nx) && (0.42..=0.74).contains(&ny);
                    if in_top_bar || in_mid_bar || in_bot_bar || in_stem {
                        (r, g, b) = (248, 250, 252);
                    }
                }
            }

            let idx = ((y * size + x) * 4) as usize;
            buf[idx] = r;
            buf[idx + 1] = g;
            buf[idx + 2] = b;
            buf[idx + 3] = 255;
        }
    }

    window::icon::from_rgba(buf, size, size).ok()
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
