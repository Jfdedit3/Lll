#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod backend;
use eframe::egui::{self, Color32, RichText, Vec2, Frame, Margin, CornerRadius};
use serde::{Deserialize, Serialize};
use std::{fs, sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc}, thread};

const BG: Color32 = Color32::from_rgb(18,18,19);
const SIDE: Color32 = Color32::from_rgb(14,14,15);
const SURFACE: Color32 = Color32::from_rgb(31,31,33);
const MUTED: Color32 = Color32::from_rgb(155,155,160);

#[derive(Clone, Serialize, Deserialize)]
struct Message { user: bool, text: String }
#[derive(Clone, Serialize, Deserialize, Default)]
struct Chat { title: String, messages: Vec<Message> }
#[derive(Default, Serialize, Deserialize)]
struct Store { chats: Vec<Chat>, model: String }
enum Event { Models(backend::Result<Vec<String>>), Reply(usize, backend::Result<String>) }
#[derive(PartialEq, Clone, Copy)]
enum Page { Chat, Models, Prompts, Documents, Workspace, Settings }

struct Studio {
    store: Store, selected: usize, page: Page, models: Vec<String>,
    draft: String, search: String, status: String, busy: bool, loading: bool,
    doc: Option<(String, String)>, tx: mpsc::Sender<Event>, rx: mpsc::Receiver<Event>,
    cancel: Arc<AtomicBool>, sidebar: bool,
}
impl Studio {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = BG;
        visuals.window_fill = BG;
        visuals.extreme_bg_color = SIDE;
        visuals.widgets.inactive.bg_fill = SURFACE;
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(44,44,47);
        visuals.widgets.active.bg_fill = Color32::from_rgb(57,57,61);
        visuals.override_text_color = Some(Color32::from_rgb(232,232,235));
        cc.egui_ctx.set_visuals(visuals);
        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = Vec2::new(8., 10.);
        style.spacing.button_padding = Vec2::new(12., 8.);
        cc.egui_ctx.set_style(style);
        let mut store: Store = fs::read(backend::data_dir().join("history.json")).ok()
            .and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if store.chats.is_empty() { store.chats.push(Chat::default()); }
        let selected = store.chats.len()-1;
        let (tx, rx) = mpsc::channel();
        let mut app = Self { store, selected, page: Page::Chat, models: vec![], draft: String::new(),
            search: String::new(), status: String::new(), busy: false, loading: false, doc: None, tx, rx,
            cancel: Arc::new(AtomicBool::new(false)), sidebar: true };
        app.refresh(&cc.egui_ctx);
        app
    }
    fn save(&mut self) {
        let dir = backend::data_dir();
        let res = fs::create_dir_all(&dir).and_then(|_| {
            let bytes = serde_json::to_vec_pretty(&self.store).map_err(std::io::Error::other)?;
            fs::write(dir.join("history.json"), bytes)
        });
        if let Err(e) = res { self.status = format!("Historique : {e}"); }
    }
    fn new_chat(&mut self) {
        if self.busy { return; }
        if !self.store.chats[self.selected].messages.is_empty() {
            self.store.chats.push(Chat::default()); self.selected = self.store.chats.len()-1;
        }
        self.draft.clear(); self.doc = None; self.page = Page::Chat; self.status.clear(); self.save();
    }
    fn refresh(&mut self, ctx: &egui::Context) {
        if self.loading || self.busy { return; }
        self.loading = true;
        let tx = self.tx.clone(); let ctx = ctx.clone();
        thread::spawn(move || { let _ = tx.send(Event::Models(backend::models())); ctx.request_repaint(); });
    }
    fn send(&mut self, ctx: &egui::Context) {
        if self.busy || self.loading || self.draft.trim().is_empty() { return; }
        if !self.models.contains(&self.store.model) { self.status = "Sélectionnez un modèle gratuit disponible.".into(); return; }
        let text = self.draft.trim().to_owned();
        let mut full = text.clone();
        if let Some((name, content)) = &self.doc { full.push_str(&format!("\n\nDocument joint ({name}):\n{content}")); }
        let chat = &mut self.store.chats[self.selected];
        let mut messages = chat.messages.clone();
        messages.push(Message { user: true, text: full.clone() });
        let transcript = messages.iter().map(|m| format!("{}: {}", if m.user {"User"} else {"Assistant"}, m.text)).collect::<Vec<_>>().join("\n\n");
        if transcript.encode_utf16().count() > 11000 { self.status = "Contexte trop long. Réduisez le texte ou ouvrez un nouveau chat.".into(); return; }
        if chat.title.is_empty() { chat.title = text.chars().take(42).collect(); }
        chat.messages.push(Message { user: true, text: full });
        self.draft.clear(); self.doc = None;
        self.start_reply(ctx, transcript);
    }
    fn retry(&mut self, ctx: &egui::Context) {
        if self.busy || self.loading { return; }
        if !self.models.contains(&self.store.model) {
            self.status = "Sélectionnez un modèle gratuit disponible.".into(); return;
        }
        let chat = &self.store.chats[self.selected];
        if !chat.messages.last().is_some_and(|m| m.user) { return; }
        let transcript = chat.messages.iter().map(|m| format!("{}: {}", if m.user {"User"} else {"Assistant"}, m.text)).collect::<Vec<_>>().join("\n\n");
        if transcript.encode_utf16().count() > 11000 {
            self.status = "Contexte trop long. Ouvrez un nouveau chat.".into(); return;
        }
        self.start_reply(ctx, transcript);
    }
    fn start_reply(&mut self, ctx: &egui::Context, transcript: String) {
        self.status.clear(); self.busy = true; self.save();
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone(); let tx = self.tx.clone(); let ctx = ctx.clone();
        let model = self.store.model.clone(); let idx = self.selected;
        thread::spawn(move || { let _ = tx.send(Event::Reply(idx, backend::reply(&model, &transcript, cancel))); ctx.request_repaint(); });
    }
    fn poll(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Models(r) => {
                    self.loading = false;
                    match r {
                        Ok(m) => { self.models = m; if !self.models.contains(&self.store.model) { self.store.model = self.models[0].clone(); } self.status.clear(); self.save(); }
                        Err(e) => { self.models.clear(); self.status = e; }
                    }
                }
                Event::Reply(i, r) => {
                    self.busy = false;
                    match r {
                        Ok(text) => { if let Some(chat) = self.store.chats.get_mut(i) { chat.messages.push(Message {user:false, text}); } self.status.clear(); }
                        Err(e) => self.status = e,
                    }
                    self.save();
                }
            }
        }
    }
    fn import(&mut self) {
        if let Some(path) = rfd::FileDialog::new().add_filter("Texte et code", &["txt","md","rs","py","json","toml","csv","js"]).pick_file() {
            match fs::metadata(&path).and_then(|m| if m.len() > 40000 { Err(std::io::Error::other("Fichier trop volumineux")) } else { fs::read_to_string(&path) }) {
                Ok(content) if content.encode_utf16().count() <= 8000 => {
                    self.doc = Some((path.file_name().unwrap_or_default().to_string_lossy().into_owned(), content)); self.page = Page::Chat;
                }
                Ok(_) => self.status = "Document trop long (8 000 caractères maximum).".into(),
                Err(e) => self.status = format!("Document : {e}"),
            }
        }
    }
    fn nav(&mut self, ui: &mut egui::Ui, name: &str, page: Page) {
        if ui.add_sized([ui.available_width(), 35.], egui::Button::new(name).fill(if self.page==page {SURFACE} else {SIDE})).clicked() { self.page = page; }
    }
    fn side(&mut self, ctx: &egui::Context) {
        if !self.sidebar {return;}
        egui::SidePanel::left("sidebar").exact_width(232.).resizable(false)
            .frame(Frame::new().fill(SIDE).inner_margin(Margin::same(13))).show(ctx, |ui| {
            ui.horizontal(|ui| { ui.label(RichText::new("◉").size(25.)); ui.label(RichText::new("Open Chat Studio").size(17.).strong()); if ui.small_button("‹").clicked() {self.sidebar=false;} });
            ui.add_space(12.);
            if ui.add_enabled(!self.busy, egui::Button::new("+  Nouveau chat").min_size(Vec2::new(ui.available_width(), 36.))).clicked() { self.new_chat(); }
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Rechercher un chat").desired_width(f32::INFINITY));
            self.nav(ui, "Workspace", Page::Workspace);
            self.nav(ui, "Modèles", Page::Models);
            self.nav(ui, "Prompts", Page::Prompts);
            self.nav(ui, "Documents", Page::Documents);
            ui.add_space(8.); ui.label(RichText::new("Chats").color(MUTED)); ui.separator();
            egui::TopBottomPanel::bottom("profile").frame(Frame::new().fill(SIDE)).show_inside(ui, |ui| {
                ui.horizontal(|ui| { ui.label(RichText::new("●").color(Color32::LIGHT_GREEN)); ui.label("Utilisateur local"); if ui.button("Paramètres").clicked() {self.page=Page::Settings;} });
            });
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (i,c) in self.store.chats.iter().enumerate().rev() {
                    if c.title.is_empty() || !c.title.to_lowercase().contains(&self.search.to_lowercase()) {continue;}
                    if ui.add_enabled(!self.busy, egui::Button::new(&c.title).selected(i==self.selected).min_size(Vec2::new(ui.available_width(),30.))).clicked() {self.selected=i; self.page=Page::Chat; self.doc=None; self.draft.clear();}
                }
            });
        });
    }
    fn header(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("header").frame(Frame::new().fill(BG).inner_margin(Margin::same(12))).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if !self.sidebar && ui.button("☰").clicked() {self.sidebar=true;}
                ui.add_enabled_ui(!self.busy && !self.loading, |ui| {
                    egui::ComboBox::from_id_salt("model").width(240.).selected_text(if self.store.model.is_empty() {"Choisir un modèle"} else {self.store.model.as_str()}).show_ui(ui, |ui| {
                        for m in &self.models { ui.selectable_value(&mut self.store.model, m.clone(), m); }
                    });
                });
                if ui.add_enabled(!self.busy, egui::Button::new("+")).clicked() {self.new_chat();}
                if ui.add_enabled(!self.busy && !self.loading, egui::Button::new("Actualiser")).clicked() {self.refresh(ctx);}
                if ui.button("Paramètres").clicked() {self.page=Page::Settings;}
                ui.label(RichText::new("OpenCode • Free").color(MUTED));
            });
        });
    }
    fn welcome(&mut self, ui: &mut egui::Ui) {
        ui.add_space((ui.available_height()*0.22).max(15.));
        ui.vertical_centered(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(72.), egui::Sense::hover());
            ui.painter().circle_filled(rect.center(), 36., Color32::WHITE);
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "OI", egui::FontId::proportional(34.), SIDE);
            ui.add_space(13.);
            ui.label(RichText::new("Bienvenue sur Open Chat Studio").size(30.).strong());
            ui.label(RichText::new("Commencez une nouvelle conversation pour discuter avec votre modèle.").size(16.).color(MUTED));
            ui.add_space(24.);
            let width = ((ui.available_width()-32.)/4.).clamp(110.,190.);
            ui.horizontal_wrapped(|ui| {
                for (label,page) in [("+  Nouveau chat",Page::Chat),("Explorer les modèles",Page::Models),("Parcourir les prompts",Page::Prompts),("Importer un document",Page::Documents)] {
                    if ui.add_sized([width,70.], egui::Button::new(label)).clicked() {
                        if page==Page::Documents {self.import();} else {self.page=page;}
                    }
                }
            });
        });
    }
    fn chat(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("composer").frame(Frame::new().fill(BG).inner_margin(Margin::same(16))).show_inside(ui, |ui| {
            if let Some((name,_))=&self.doc {
                ui.horizontal(|ui| {ui.label(format!("Document : {name}"));});
                if ui.button("Retirer le document").clicked(){self.doc=None;}
            }
            if !self.status.is_empty(){ui.label(RichText::new(&self.status).color(Color32::LIGHT_RED));}
            if !self.busy && self.store.chats[self.selected].messages.last().is_some_and(|m| m.user) {
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.loading && self.models.contains(&self.store.model), egui::Button::new("Réessayer le dernier message")).clicked() { self.retry(ctx); }
                    if ui.button("Changer de modèle").clicked() { self.page = Page::Models; }
                });
            }
            Frame::new().fill(SURFACE).corner_radius(CornerRadius::same(18)).inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.busy,egui::Button::new("+")).clicked(){self.import();}
                    let w=(ui.available_width()-100.).max(80.);
                    ui.add_sized([w,48.],egui::TextEdit::multiline(&mut self.draft).hint_text("Envoyer un message…").desired_rows(2));
                    if self.busy {
                        if ui.button("Arrêter").clicked(){self.cancel.store(true,Ordering::Relaxed);}
                    } else if ui.add_enabled(!self.loading && !self.draft.trim().is_empty(),egui::Button::new("Envoyer")).clicked(){self.send(ctx);}
                });
            });
            ui.vertical_centered(|ui| {ui.label(RichText::new("Les modèles peuvent faire des erreurs. Vérifiez les informations importantes.").size(11.).color(MUTED));});
        });
        if self.store.chats[self.selected].messages.is_empty() {self.welcome(ui);}
        else {
            egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
                for msg in &self.store.chats[self.selected].messages {
                    ui.add_space(12.);
                    ui.label(RichText::new(if msg.user {"Vous"} else {"◉  Assistant"}).strong().color(MUTED));
                    Frame::new().fill(if msg.user {SURFACE} else {BG}).corner_radius(CornerRadius::same(12)).inner_margin(Margin::same(13)).show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(&msg.text).size(15.)).selectable(true).wrap());
                        if ui.small_button("Copier").clicked(){ctx.copy_text(msg.text.clone());}
                    });
                }
                if self.busy {ui.horizontal(|ui|{ui.spinner();ui.label("OpenCode réfléchit…");});}
            });
        }
    }
}
impl eframe::App for Studio {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll(); self.side(ctx); self.header(ctx);
        egui::CentralPanel::default().frame(Frame::new().fill(BG).inner_margin(Margin::same(20))).show(ctx, |ui| {
            match self.page {
                Page::Chat => self.chat(ui,ctx),
                Page::Models => {
                    ui.heading("Modèles gratuits OpenCode");
                    ui.label("Catalogue chargé depuis le client officiel. Aucun modèle payant proposé.");
                    if ui.button("Retour à la conversation").clicked() { self.page = Page::Chat; }
                    if ui.add_enabled(!self.busy&&!self.loading,egui::Button::new("Actualiser le catalogue")).clicked(){self.refresh(ctx);}
                    if self.loading{ui.spinner();}
                    for m in &self.models {
                        if ui.add_enabled(!self.busy,egui::Button::new(m).selected(self.store.model==*m)).clicked(){self.store.model=m.clone();}
                    }
                    if !self.status.is_empty(){ui.label(&self.status);}
                    if ui.button("Connexion OpenCode").clicked(){if let Err(e)=backend::login(){self.status=e;}}
                }
                Page::Prompts => {
                    ui.heading("Prompts");
                    for (title,prompt) in [("Expliquer du code","Explique ce code étape par étape :\n"),("Écrire un programme","Écris un programme en Rust qui "),("Résumer un texte","Résume ce texte en français :\n"),("Corriger une erreur","Aide-moi à corriger cette erreur :\n")] {
                        if ui.button(title).clicked(){self.draft=prompt.into();self.page=Page::Chat;}
                    }
                }
                Page::Documents => {
                    ui.heading("Documents");
                    ui.label("Importer un fichier texte ou source et l'envoyer avec votre prochain message. Le contenu sera transmis à OpenCode.");
                    if ui.add_enabled(!self.busy,egui::Button::new("Importer un document")).clicked(){self.import();}
                }
                Page::Workspace => {
                    ui.heading("Workspace"); ui.label(format!("{} conversations locales",self.store.chats.iter().filter(|c|!c.messages.is_empty()).count()));
                    if ui.add_enabled(!self.busy,egui::Button::new("Nouveau chat")).clicked(){self.new_chat();}
                    if ui.button("Reprendre la conversation").clicked(){self.page=Page::Chat;}
                }
                Page::Settings => {
                    ui.heading("Paramètres");
                    ui.label("Open Chat Studio 0.1.1 — Windows x64");
                    ui.label("Moteur : OpenCode CLI officiel. Les données de conversation sont enregistrées localement, et les prompts sont envoyés au fournisseur du modèle.");
                    ui.label(backend::data_dir().display().to_string());
                    if ui.button("Connexion OpenCode (terminal)").clicked(){self.status=backend::login().err().unwrap_or_else(||"Terminez la connexion puis actualisez les modèles.".into());}
                    if ui.add_enabled(!self.busy,egui::Button::new("Supprimer la conversation sélectionnée")).clicked(){
                        self.store.chats.remove(self.selected);if self.store.chats.is_empty(){self.store.chats.push(Chat::default());}
                        self.selected=self.store.chats.len()-1;self.draft.clear();self.doc=None;self.save();self.page=Page::Chat;
                    }
                    if !self.status.is_empty(){ui.label(&self.status);}
                }
            }
        });
    }
}
impl Drop for Studio {fn drop(&mut self){self.cancel.store(true,Ordering::Relaxed);self.save();}}
fn main() -> eframe::Result<()> {
    eframe::run_native("Open Chat Studio", eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1280.,850.]).with_min_inner_size([850.,580.]),
        ..Default::default()
    }, Box::new(|cc| Ok(Box::new(Studio::new(cc)))))
}
