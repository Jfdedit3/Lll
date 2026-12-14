#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod backend;
mod api;
mod build;
mod agent;
mod updater;
use api::Provider;
use eframe::egui::{self, Color32, RichText, Vec2, Frame, Margin, CornerRadius};
use serde::{Deserialize, Serialize};
use std::{fs, sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc}, thread};

const BG: Color32 = Color32::from_rgb(17,17,18);
const SIDE: Color32 = Color32::from_rgb(14,14,15);
const SURFACE: Color32 = Color32::from_rgb(31,31,33);
const MUTED: Color32 = Color32::from_rgb(155,155,160);

#[derive(Clone, Serialize, Deserialize)]
struct Message { user: bool, text: String }
#[derive(Clone, Serialize, Deserialize, Default)]
struct Chat { title: String, messages: Vec<Message> }
#[derive(Default, Serialize, Deserialize)]
struct Store { chats: Vec<Chat>, model: String, #[serde(default)] provider: Provider, #[serde(default)] custom_base: String, #[serde(default)] auto_update: Option<bool> }
enum Event { Models(backend::Result<api::ModelCatalog>), Reply(usize, backend::Result<String>), Build(backend::Result<String>), UpdateCheck(backend::Result<Option<updater::Update>>), UpdateDownload(backend::Result<std::path::PathBuf>) }
#[derive(PartialEq, Clone, Copy)]
enum Page { Chat, Models, Prompts, Documents, Workspace, Settings, Providers, Build }

struct Studio {
    store: Store, selected: usize, page: Page, models: Vec<String>,
    draft: String, search: String, status: String, busy: bool, loading: bool,
    doc: Option<(String, String)>, tx: mpsc::Sender<Event>, rx: mpsc::Receiver<Event>,
    cancel: Arc<AtomicBool>, sidebar: bool,
    api_key: String, custom_draft: String, manual_model: String, model_search: String,
    workspace: agent::Session,
    unverified_models: Vec<String>, catalog_note: String,
    picker_open: bool, picker_search: String, picker_free: bool, picker_verified: bool,
    update: Option<updater::Update>, update_path: Option<std::path::PathBuf>, update_checking: bool, update_downloading: bool, update_notice: String,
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
        style.spacing.item_spacing = Vec2::new(8., 6.);
        style.spacing.button_padding = Vec2::new(10., 6.);
        style.spacing.interact_size.y = 30.;
        style.text_styles.insert(egui::TextStyle::Body,egui::FontId::proportional(14.));
        style.text_styles.insert(egui::TextStyle::Button,egui::FontId::proportional(14.));
        style.text_styles.insert(egui::TextStyle::Heading,egui::FontId::proportional(24.));
        cc.egui_ctx.set_style(style);
        let mut store: Store = fs::read(backend::data_dir().join("history.json")).ok()
            .and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if store.chats.is_empty() { store.chats.push(Chat::default()); }
        let selected = store.chats.len()-1;
        let (tx, rx) = mpsc::channel();
        let custom_draft = store.custom_base.clone();
        if store.provider != Provider::OpenCode {store.model.clear();}
        let mut app = Self { store, selected, page: Page::Chat, models: vec![], draft: String::new(),
            search: String::new(), status: String::new(), busy: false, loading: false, doc: None, tx, rx,
            cancel: Arc::new(AtomicBool::new(false)), sidebar: true,
            api_key: String::new(), custom_draft, manual_model: String::new(), model_search: String::new(), workspace: agent::Session::default(), unverified_models: Vec::new(), catalog_note: String::new(), picker_open: false, picker_search: String::new(), picker_free: false, picker_verified: false, update:None, update_path:None, update_checking:false, update_downloading:false, update_notice:String::new() };
        app.refresh(&cc.egui_ctx);
        if app.store.auto_update.unwrap_or(true){app.check_update(&cc.egui_ctx);}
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
        self.model_search.clear();
        let tx = self.tx.clone(); let ctx = ctx.clone();
        let provider = self.store.provider; let custom = self.store.custom_base.clone();
        thread::spawn(move || { let _ = tx.send(Event::Models(api::models(provider, &custom))); ctx.request_repaint(); });
    }
    fn set_provider(&mut self, provider: Provider, ctx: &egui::Context) {
        if self.busy || self.loading || self.store.provider == provider { return; }
        self.store.provider = provider;
        self.picker_open=false;self.picker_search.clear();self.picker_free=false;self.picker_verified=false;
        self.store.model.clear(); self.models.clear(); self.unverified_models.clear(); self.catalog_note.clear(); self.api_key.clear(); self.manual_model.clear();
        self.model_search.clear(); self.status.clear(); self.save();
        if provider == Provider::OpenCode || provider.connected(&self.store.custom_base) { self.refresh(ctx); }
    }
    fn send(&mut self, ctx: &egui::Context) {
        if self.busy || self.loading || self.draft.trim().is_empty() { return; }
        if !self.models.contains(&self.store.model) { self.status = "Sélectionnez un modèle disponible.".into(); return; }
        let text = self.draft.trim().to_owned();
        let mut full = text.clone();
        if let Some((name, content)) = &self.doc { full.push_str(&format!("\n\nDocument joint ({name}):\n{content}")); }
        let chat = &mut self.store.chats[self.selected];
        let mut messages = chat.messages.clone();
        messages.push(Message { user: true, text: full.clone() });
        let transcript = messages.iter().map(|m| format!("{}: {}", if m.user {"User"} else {"Assistant"}, m.text)).collect::<Vec<_>>().join("\n\n");
        if self.store.provider == Provider::OpenCode && transcript.encode_utf16().count() > 11000 { self.status = "Contexte trop long. Réduisez le texte ou ouvrez un nouveau chat.".into(); return; }
        if chat.title.is_empty() { chat.title = text.chars().take(42).collect(); }
        chat.messages.push(Message { user: true, text: full });
        self.draft.clear(); self.doc = None;
        self.start_reply(ctx, transcript);
    }
    fn retry(&mut self, ctx: &egui::Context) {
        if self.busy || self.loading { return; }
        if !self.models.contains(&self.store.model) {
            self.status = "Sélectionnez un modèle disponible.".into(); return;
        }
        let chat = &self.store.chats[self.selected];
        if !chat.messages.last().is_some_and(|m| m.user) { return; }
        let transcript = chat.messages.iter().map(|m| format!("{}: {}", if m.user {"User"} else {"Assistant"}, m.text)).collect::<Vec<_>>().join("\n\n");
        if self.store.provider == Provider::OpenCode && transcript.encode_utf16().count() > 11000 {
            self.status = "Contexte trop long. Ouvrez un nouveau chat.".into(); return;
        }
        self.start_reply(ctx, transcript);
    }
    fn start_reply(&mut self, ctx: &egui::Context, transcript: String) {
        self.status.clear(); self.busy = true; self.save();
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone(); let tx = self.tx.clone(); let ctx = ctx.clone();
        let model = self.store.model.clone(); let idx = self.selected;
        let provider = self.store.provider; let custom = self.store.custom_base.clone();
        let messages = self.store.chats[idx].messages.clone();
        thread::spawn(move || {
            let result = if provider == Provider::OpenCode { backend::reply(&model, &transcript, cancel) }
                else { api::reply(provider, &custom, &model, &messages, &cancel) };
            let _ = tx.send(Event::Reply(idx, result)); ctx.request_repaint();
        });
    }
    fn check_update(&mut self,ctx:&egui::Context){
        if self.update_checking||self.update_downloading{return;}
        self.update_checking=true;self.update_notice="Recherche des mises à jour…".into();
        let tx=self.tx.clone();let ctx=ctx.clone();
        thread::spawn(move||{let _=tx.send(Event::UpdateCheck(updater::check()));ctx.request_repaint();});
    }
    fn update_controls(&mut self,ui:&mut egui::Ui,ctx:&egui::Context){
        if let Some(update)=self.update.clone(){
            ui.horizontal_wrapped(|ui|{
                ui.label(RichText::new(format!("Mise à jour {} disponible",update.tag)).strong());
                if self.update_downloading{ui.spinner();ui.label("Téléchargement et vérification SHA-256…");}
                else if let Some(path)=self.update_path.clone(){
                    if ui.add_enabled(!self.busy&&!self.loading,egui::Button::new("Installer et fermer")).clicked(){
                        let yes=rfd::MessageDialog::new().set_title("Installer la mise à jour").set_description("Fermer Open Chat Studio et lancer l'installation ? L'historique Chat est conservé. La session Build et ses propositions non enregistrées seront perdues. L'installateur n'est pas signé.").set_buttons(rfd::MessageButtons::YesNo).show();
                        if yes==rfd::MessageDialogResult::Yes{
                            self.save();
                            match updater::launch(&path,&update){Ok(())=>ctx.send_viewport_cmd(egui::ViewportCommand::Close),Err(e)=>self.update_notice=e}
                        }
                    }
                }else if ui.button("Télécharger la mise à jour").clicked(){
                    self.update_downloading=true;self.update_notice.clear();
                    let tx=self.tx.clone();let ctx=ctx.clone();
                    thread::spawn(move||{let _=tx.send(Event::UpdateDownload(updater::download(&update)));ctx.request_repaint();});
                }
            });
        }
        if !self.update_notice.is_empty(){ui.label(RichText::new(&self.update_notice).size(12.).color(MUTED));}
    }
    fn poll(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::UpdateCheck(r)=>{
                    self.update_checking=false;
                    match r{
                        Ok(Some(u))=>{
                            if self.update.as_ref().map(|old|&old.tag)!=Some(&u.tag){self.update_path=None;}
                            self.update=Some(u);self.update_notice.clear();
                        }
                        Ok(None)=>{self.update=None;self.update_path=None;self.update_notice="Aucune version plus récente disponible.".into();}
                        Err(e)=>self.update_notice=e
                    }
                }
                Event::UpdateDownload(r)=>{
                    self.update_downloading=false;
                    match r{Ok(path)=>{self.update_path=Some(path);self.update_notice="Téléchargement vérifié. Installation prête.".into();},Err(e)=>self.update_notice=e}
                }
                Event::Models(r) => {
                    self.loading = false;
                    match r {
                        Ok(m) => {
                            self.models = m.ids; self.unverified_models=m.unverified; self.catalog_note=m.note;
                            if !self.models.contains(&self.store.model) {
                                if matches!(self.store.provider,Provider::OpenCode|Provider::Ollama) { self.store.model = self.models.first().cloned().unwrap_or_default(); }
                                else { self.store.model.clear(); }
                            }
                            self.status.clear(); self.save();
                        }
                        Err(e) => { self.models.clear(); self.unverified_models.clear(); self.catalog_note.clear(); self.status = e; }
                    }
                }
                Event::Build(r) => {
                    self.busy=false;
                    match r {Ok(text)=>{self.workspace.failed=false;agent::receive(&mut self.workspace,text);self.status.clear();},Err(e)=>{self.workspace.failed=true;self.status=e;}}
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
        if ui.add_enabled(!self.busy,egui::Button::new(name).frame(self.page==page).min_size(Vec2::new(0.,30.))).clicked(){self.page=page;}
    }
    fn side(&mut self, ctx: &egui::Context) {
        if !self.sidebar {return;}
        egui::SidePanel::left("sidebar").exact_width(244.).resizable(false)
            .frame(Frame::new().fill(SIDE).inner_margin(Margin::same(14))).show(ctx, |ui| {
            egui::TopBottomPanel::bottom("profile").frame(Frame::new().fill(SIDE).inner_margin(Margin::same(4))).show_inside(ui, |ui| {
                ui.horizontal(|ui|{
                    let (r,_)=ui.allocate_exact_size(Vec2::splat(28.),egui::Sense::hover());
                    ui.painter().circle_filled(r.center(),14.,Color32::from_rgb(49,54,61));
                    ui.painter().text(r.center(),egui::Align2::CENTER_CENTER,"U",egui::FontId::proportional(14.),Color32::WHITE);
                    ui.painter().circle_filled(r.right_bottom()-Vec2::splat(3.),4.,Color32::LIGHT_GREEN);
                    ui.label("Utilisateur local");
                    if ui.button("⚙").on_hover_text("Paramètres").clicked(){self.page=Page::Settings;}
                });
            });
            ui.horizontal(|ui|{
                let (r,_)=ui.allocate_exact_size(Vec2::splat(29.),egui::Sense::hover());
                ui.painter().circle_filled(r.center(),14.5,Color32::WHITE);
                ui.painter().text(r.center(),egui::Align2::CENTER_CENTER,"OI",egui::FontId::proportional(16.),SIDE);
                ui.label(RichText::new("Open Chat Studio").size(15.).strong());
                if ui.add(egui::Button::new("‹").frame(false)).clicked(){self.sidebar=false;}
            });
            ui.add_space(16.);
            if ui.add_enabled(!self.busy,egui::Button::new("+   Nouveau chat").frame(false).min_size(Vec2::new(0.,32.))).clicked(){self.new_chat();}
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Rechercher").desired_width(f32::INFINITY).margin(Margin::same(8)));
            ui.add_space(5.);
            ui.horizontal(|ui|{
                if ui.add_enabled(!self.busy,egui::Button::new("Chat").selected(self.page==Page::Chat).min_size(Vec2::new(93.,30.))).clicked(){self.page=Page::Chat;}
                if ui.add_enabled(!self.busy,egui::Button::new("Build").selected(self.page==Page::Build).min_size(Vec2::new(93.,30.))).clicked(){self.page=Page::Build;}
            });
            ui.add_space(6.);
            self.nav(ui,"▦   Workspace",Page::Workspace);
            self.nav(ui,"◇   Modèles",Page::Models);
            self.nav(ui,"⊕   Fournisseurs",Page::Providers);
            self.nav(ui,"✎   Prompts",Page::Prompts);
            self.nav(ui,"▤   Documents",Page::Documents);
            ui.add_space(14.);ui.label(RichText::new("Chats").color(MUTED).size(12.));
            egui::ScrollArea::vertical().id_salt("history").show(ui,|ui|{
                for (i,c) in self.store.chats.iter().enumerate().rev(){
                    if c.title.is_empty()||!c.title.to_lowercase().contains(&self.search.to_lowercase()){continue;}
                    if ui.add_enabled(!self.busy,egui::Button::new(short_label(&c.title,28)).frame(i==self.selected)).on_hover_text(&c.title).clicked(){self.selected=i;self.page=Page::Chat;self.doc=None;self.draft.clear();}
                }
            });
        });
    }
    fn header(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("header").frame(Frame::new().fill(BG).inner_margin(Margin::same(12))).show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if !self.sidebar && ui.button("☰").clicked(){self.sidebar=true;}
                let mut provider=self.store.provider;
                ui.add_enabled_ui(!self.busy&&!self.loading,|ui|{
                    egui::ComboBox::from_id_salt("provider").selected_text(provider.name()).show_ui(ui,|ui|{
                        for p in Provider::ALL {ui.selectable_value(&mut provider,p,p.name());}
                    });
                });
                self.set_provider(provider,ctx);
                let name=if self.store.model.is_empty(){"Choisir un modèle".to_owned()}else{short_label(&self.store.model,32)};
                if ui.add_enabled(!self.busy,egui::Button::new(format!("{name}  ▾")).min_size(Vec2::new(220.,32.))).on_hover_text(&self.store.model).clicked(){
                    self.picker_open=true;self.picker_search.clear();
                }
                if ui.add_enabled(!self.busy,egui::Button::new("+").frame(false)).on_hover_text("Nouveau chat").clicked(){self.new_chat();}
                if ui.add_enabled(!self.busy&&!self.loading,egui::Button::new("↻").frame(false)).on_hover_text("Actualiser les modèles").clicked(){self.refresh(ctx);}
                if ui.add(egui::Button::new("⚙").frame(false)).on_hover_text("Paramètres").clicked(){self.page=Page::Settings;}
            });
        });
    }
    fn model_picker(&mut self, ctx: &egui::Context) {
        if !self.picker_open{return;}
        if self.busy || ctx.input(|i|i.key_pressed(egui::Key::Escape)){self.picker_open=false;return;}
        let mut open=self.picker_open;
        let mut choice=None;
        let width=(ctx.screen_rect().width()-60.).clamp(280.,640.);
        let height=(ctx.screen_rect().height()-240.).clamp(120.,420.);
        egui::Window::new("Choisir un modèle").id(egui::Id::new("large_model_picker"))
            .open(&mut open).anchor(egui::Align2::CENTER_CENTER,Vec2::ZERO)
            .collapsible(false).resizable(true).default_width(width).default_height(height+130.)
            .show(ctx,|ui|{
                ui.set_min_width(width-20.);
                ui.horizontal(|ui|{
                    ui.label(RichText::new(self.store.provider.name()).strong().size(17.));
                    ui.label(RichText::new(format!("{} modèles",self.models.len())).color(MUTED));
                    if ui.add_enabled(!self.loading,egui::Button::new("Actualiser")).clicked(){self.refresh(ctx);}
                });
                ui.add(egui::TextEdit::singleline(&mut self.picker_search).hint_text("Rechercher un modèle…").desired_width(f32::INFINITY).margin(Margin::same(9)));
                ui.horizontal(|ui|{
                    if self.store.provider==Provider::OpenRouter{ui.checkbox(&mut self.picker_free,"Gratuits (:free)");}
                    ui.checkbox(&mut self.picker_verified,"API uniquement");
                    if ui.button("Effacer les filtres").clicked(){self.picker_search.clear();self.picker_free=false;self.picker_verified=false;}
                });
                if self.loading{ui.spinner();ui.label("Chargement du catalogue…");}
                let query=self.picker_search.to_lowercase();
                let free=self.store.provider==Provider::OpenRouter&&self.picker_free;
                let visible:Vec<&String>=self.models.iter().filter(|m|m.to_lowercase().contains(&query)&&(!free||m.ends_with(":free")||m.as_str()=="openrouter/free")&&(!self.picker_verified||!self.unverified_models.contains(m))).collect();
                ui.label(RichText::new(format!("{} résultat(s)",visible.len())).color(MUTED));
                if visible.is_empty(){ui.label(if self.loading{"Chargement…"}else{"Aucun résultat. Effacez les filtres ou vérifiez votre fournisseur."});}
                let count=visible.len();
                egui::ScrollArea::vertical().id_salt("large_model_list").auto_shrink([false,false]).max_height(height).show_rows(ui,38.,count,|ui,range|{
                    for idx in range{
                        let m=visible[idx];
                        let label=if self.unverified_models.contains(m){format!("{m}  • catalogue")}else{m.clone()};
                        if ui.add_enabled(!self.loading,egui::Button::new(label).selected(self.store.model==*m).min_size(Vec2::new(ui.available_width(),34.))).on_hover_text(m.as_str()).clicked(){choice=Some(m.clone());}
                    }
                });
                if !self.catalog_note.is_empty(){ui.label(RichText::new(&self.catalog_note).size(11.).color(MUTED));}
            });
        self.picker_open=open;
        if let Some(model)=choice{self.store.model=model;self.picker_open=false;self.save();}
    }
    fn build_send(&mut self,ctx:&egui::Context,task:String){
        if self.busy||self.loading||task.trim().is_empty(){return;}
        if !self.models.contains(&self.store.model){self.status="Choisissez un modèle disponible.".into();return;}
        let Some(root)=self.workspace.root.clone()else{self.status="Autorisez d'abord un dossier.".into();return;};
        if !self.workspace.edits.is_empty()&&self.workspace.edits.iter().any(|e|!e.applied){
            let yes=rfd::MessageDialog::new().set_title("Propositions en attente").set_description("Abandonner les modifications non appliquées et envoyer le nouveau message ?").set_buttons(rfd::MessageButtons::YesNo).show();
            if yes!=rfd::MessageDialogResult::Yes{return;}
        }
        let yes=rfd::MessageDialog::new().set_title("Envoyer au modèle").set_description(format!("Envoyer votre demande, une liste limitée de noms de fichiers du projet et le contenu des fichiers déjà autorisés à {} ? Aucun fichier ne sera modifié automatiquement.",self.store.provider.name())).set_buttons(rfd::MessageButtons::YesNo).show();
        if yes!=rfd::MessageDialogResult::Yes{return;}
        self.workspace.history.push(Message{user:true,text:task.clone()});self.workspace.last_task=task;
        self.workspace.draft.clear();self.workspace.reads.clear();self.workspace.edits.clear();
        self.start_build(ctx,root);
    }
    fn start_build(&mut self,ctx:&egui::Context,root:std::path::PathBuf){
        self.workspace.failed=false;self.status.clear();self.busy=true;self.cancel=Arc::new(AtomicBool::new(false));
        let cancel=self.cancel.clone();let tx=self.tx.clone();let ctx=ctx.clone();let provider=self.store.provider;
        let custom=self.store.custom_base.clone();let model=self.store.model.clone();
        let history=self.workspace.history.clone();let context=self.workspace.context.clone();
        thread::spawn(move||{let _=tx.send(Event::Build(agent::ask(provider,&custom,&model,&root,&history,&context,cancel)));ctx.request_repaint();});
    }
    fn build_page(&mut self,ui:&mut egui::Ui,ctx:&egui::Context){
        ui.horizontal_wrapped(|ui|{
            ui.heading("Build");
            if let Some(root)=&self.workspace.root{ui.label(RichText::new(root.display().to_string()).color(MUTED));}
        });
        ui.horizontal_wrapped(|ui|{
            if self.workspace.root.is_none(){
                if ui.add_enabled(!self.busy,egui::Button::new("Autoriser un dossier…")).clicked(){
                    if let Some(path)=rfd::FileDialog::new().pick_folder(){
                        let yes=rfd::MessageDialog::new().set_title("Accès au projet").set_description(format!("Autoriser la session Build dans {} ? Les lectures et écritures restent soumises à confirmation.",path.display())).set_buttons(rfd::MessageButtons::YesNo).show();
                        if yes==rfd::MessageDialogResult::Yes{match build::grant_root(&path){Ok(root)=>{self.workspace.root=Some(root);self.status.clear();},Err(e)=>self.status=e}}
                    }
                }
            }else{
                if ui.add_enabled(!self.busy,egui::Button::new("Révoquer l'accès")).clicked(){self.workspace=agent::Session::default();self.status.clear();}
                if let Some(root)=self.workspace.root.clone(){
                    if ui.add_enabled(!self.busy,egui::Button::new("Ouvrir PowerShell")).clicked(){
                        let yes=rfd::MessageDialog::new().set_title("Terminal Windows").set_description("Ouvrir un terminal manuel avec vos droits Windows habituels ?").set_buttons(rfd::MessageButtons::YesNo).show();
                        if yes==rfd::MessageDialogResult::Yes{if let Err(e)=build::terminal(&root){self.status=e;}}
                    }
                    if ui.add_enabled(!self.busy,egui::Button::new("Nouveau chat Build")).clicked(){self.workspace=agent::Session{root:Some(root),..Default::default()};self.status.clear();}
                    if ui.add_enabled(!self.busy,egui::Button::new("Vider le contexte fichiers")).clicked(){self.workspace.context.clear();}
                }
            }
        });
        ui.separator();
        egui::TopBottomPanel::bottom("build_composer").frame(Frame::new().fill(BG).inner_margin(Margin::same(12))).show_inside(ui,|ui|{
            if !self.status.is_empty(){ui.label(RichText::new(&self.status).color(Color32::LIGHT_RED));}
            if self.workspace.failed && !self.busy {
                ui.horizontal(|ui|{
                    if ui.add_enabled(!self.loading&&self.workspace.root.is_some()&&self.models.contains(&self.store.model),egui::Button::new("Réessayer la dernière demande")).clicked(){
                        if let Some(root)=self.workspace.root.clone(){
                            let yes=rfd::MessageDialog::new().set_title("Réessayer").set_description(format!("Renvoyer le contexte déjà autorisé à {} ({}) ? Un nouvel appel API peut être facturé.",self.store.provider.name(),self.store.model)).set_buttons(rfd::MessageButtons::YesNo).show();
                            if yes==rfd::MessageDialogResult::Yes{self.start_build(ctx,root);}
                        }
                    }
                    if ui.button("Changer de modèle").clicked(){self.picker_open=true;self.picker_search.clear();}
                });
            }
            if self.workspace.root.is_none(){ui.label("Autorisez un dossier pour envoyer une demande.");}
            Frame::new().fill(SURFACE).corner_radius(CornerRadius::same(22)).inner_margin(Margin::same(10)).show(ui,|ui|{
                ui.horizontal(|ui|{
                    let width=(ui.available_width()-100.).max(80.);
                    ui.add_sized([width,54.],egui::TextEdit::multiline(&mut self.workspace.draft).frame(false).hint_text("Demande à l'IA de créer, corriger ou analyser ton projet…").desired_rows(2));
                    if self.busy{if ui.button("Arrêter").clicked(){self.cancel.store(true,Ordering::Relaxed);}}
                    else if ui.add_enabled(!self.loading&&self.workspace.root.is_some()&&!self.workspace.draft.trim().is_empty(),egui::Button::new("Envoyer")).clicked(){let task=self.workspace.draft.trim().to_owned();self.build_send(ctx,task);}
                });
            });
            ui.label(RichText::new("Build · lecture et écriture sur confirmation · aucun lancement automatique de commande").color(MUTED).size(11.));
        });
        egui::ScrollArea::vertical().id_salt("build_conversation").stick_to_bottom(true).show(ui,|ui|{
            if self.workspace.history.is_empty(){
                ui.add_space(60.);
                ui.vertical_centered(|ui|{
                    ui.heading("Que veux-tu créer ?");
                    ui.label(RichText::new("Discute avec ton assistant de développement, même dans un dossier vide.").color(MUTED));
                    ui.add_space(18.);
                    for example in ["Crée une application Rust pour Windows.","Analyse mon projet et propose des améliorations.","Ajoute une nouvelle fonctionnalité à mon application."]{
                        if ui.button(example).clicked(){self.workspace.draft=example.to_owned();}
                    }
                });
            }
            for m in &self.workspace.history{
                ui.add_space(12.);
                ui.label(RichText::new(if m.user{"Vous"}else{"OI  Build"}).strong().color(MUTED));
                Frame::new().fill(if m.user{SURFACE}else{BG}).corner_radius(CornerRadius::same(12)).inner_margin(Margin::same(12)).show(ui,|ui|{ui.add(egui::Label::new(&m.text).selectable(true).wrap());});
            }
            if self.busy{ui.horizontal(|ui|{ui.spinner();ui.label("L'assistant Build travaille…");});}
            if !self.busy&&!self.workspace.reads.is_empty(){
                ui.separator();ui.label("L'assistant demande à lire :");
                for name in &self.workspace.reads{ui.label(name);}
                if ui.add_enabled(!self.loading&&self.models.contains(&self.store.model),egui::Button::new("Autoriser ces lectures et continuer")).clicked(){
                    if let Some(root)=self.workspace.root.clone(){
                        let yes=rfd::MessageDialog::new().set_title("Autoriser les lectures").set_description(format!("Lire et transmettre à {} ces fichiers ?\n{}",self.store.provider.name(),self.workspace.reads.join("\n"))).set_buttons(rfd::MessageButtons::YesNo).show();
                        if yes==rfd::MessageDialogResult::Yes{
                            let mut count=0;let mut errors=Vec::new();
                            for name in std::mem::take(&mut self.workspace.reads){
                                match agent::read_file(&root,&name){Ok(s)=>{self.workspace.context.insert(name,s);count+=1;},Err(e)=>errors.push(format!("{name}: {e}"))}
                            }
                            if count>0{self.workspace.history.push(Message{user:true,text:format!("Lectures autorisées. Continue la demande précédente. {}",errors.join("; "))});self.start_build(ctx,root);}
                            else{self.status=errors.join("; ");}
                        }
                    }
                }
                if ui.button("Refuser ces lectures").clicked(){self.workspace.reads.clear();}
            }
            if !self.busy{
                let root=self.workspace.root.clone();
                let mut applied=Vec::new();
                for (idx,edit) in self.workspace.edits.iter_mut().enumerate(){
                    ui.push_id(idx,|ui|{
                        ui.separator();ui.label(RichText::new(format!("{} — {}",if edit.applied{"Enregistré"}else if edit.snapshot.previous.is_some(){"Modifier"}else{"Créer"},edit.relative)).strong());
                        if !edit.applied{
                            egui::CollapsingHeader::new("Aperçu du fichier complet").default_open(true).show(ui,|ui|{
                                egui::ScrollArea::vertical().max_height(240.).show(ui,|ui|{ui.add(egui::TextEdit::multiline(&mut edit.content).code_editor().desired_width(f32::INFINITY).desired_rows(8));});
                            });
                            if ui.button("Autoriser et écrire ce fichier").clicked(){
                                if let Some(root)=&root{
                                    let yes=rfd::MessageDialog::new().set_title("Autoriser l'écriture").set_description(format!("Écrire le fichier complet {} dans le projet ?\nLe contenu existant sera remplacé.",edit.relative)).set_buttons(rfd::MessageButtons::YesNo).show();
                                    if yes==rfd::MessageDialogResult::Yes{match agent::write(root,edit){Ok(())=>{edit.applied=true;applied.push(edit.relative.clone());self.status.clear();},Err(e)=>self.status=e}}
                                }
                            }
                        }
                    });
                }
                for name in applied{self.workspace.context.remove(&name);self.workspace.history.push(Message{user:false,text:format!("Fichier enregistré localement : {name}")});}
            }
        });
    }
    fn welcome(&mut self,ui:&mut egui::Ui){
        let wide=ui.available_width();
        let card_w=((wide-56.)/4.).clamp(105.,190.);
        let columns=if wide>=600.{4}else{2};
        let group_w=(card_w*columns as f32+12.*(columns-1) as f32).min(wide);
        ui.add_space((ui.available_height()*0.25).max(12.));
        ui.vertical_centered(|ui|{
            let (r,_)=ui.allocate_exact_size(Vec2::splat(70.),egui::Sense::hover());
            ui.painter().circle_filled(r.center(),35.,Color32::WHITE);
            ui.painter().text(r.center(),egui::Align2::CENTER_CENTER,"OI",egui::FontId::proportional(34.),SIDE);
            ui.add_space(15.);
            ui.label(RichText::new("Bienvenue sur Open Chat Studio").size(30.).strong());
            ui.add_space(6.);
            ui.label(RichText::new("Commencez une nouvelle conversation pour discuter avec votre modèle.").size(16.).color(MUTED));
            ui.add_space(28.);
            let cards=[("+","Nouveau chat",Page::Chat),("◇","Explorer les modèles",Page::Models),("▤","Parcourir les prompts",Page::Prompts),("↑","Importer un document",Page::Documents)];
            for group in cards.chunks(columns){
                ui.horizontal(|ui|{
                    ui.add_space(((ui.available_width()-group_w)/2.).max(0.));
                    for (n,(symbol,label,page)) in group.iter().enumerate(){
                        if n>0{ui.add_space(4.);}
                        let (rect,response)=ui.allocate_exact_size(Vec2::new(card_w,78.),egui::Sense::click());
                        let fill=if response.hovered(){Color32::from_rgb(43,43,45)}else{SURFACE};
                        ui.painter().rect_filled(rect,14.,fill);
                        ui.painter().rect_stroke(rect,14.,egui::Stroke::new(1.,Color32::from_rgb(51,51,54)),egui::StrokeKind::Inside);
                        ui.painter().text(rect.center_top()+Vec2::new(0.,23.),egui::Align2::CENTER_CENTER,*symbol,egui::FontId::proportional(23.),Color32::WHITE);
                        ui.painter().text(rect.center_top()+Vec2::new(0.,55.),egui::Align2::CENTER_CENTER,*label,egui::FontId::proportional(if card_w<145.{11.}else{13.}),Color32::WHITE);
                        if response.clicked(){match page{Page::Documents=>self.import(),Page::Models=>{self.picker_open=true;self.picker_search.clear();},Page::Chat=>self.new_chat(),_=>self.page=*page}}
                    }
                });
                ui.add_space(6.);
            }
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
            if self.store.provider.local_without_key(&self.store.custom_base) {ui.label(RichText::new("Serveur local · les modèles cloud peuvent transmettre les données à distance.").color(MUTED));} else if self.store.provider != Provider::OpenCode { ui.label(RichText::new("API externe : facturation possible. Le contexte de ce chat est envoyé au fournisseur sélectionné.").color(MUTED)); }
            ui.vertical_centered(|ui| {
            ui.set_max_width(850.);
            Frame::new().fill(SURFACE).stroke(egui::Stroke::new(1.,Color32::from_rgb(55,55,57))).corner_radius(CornerRadius::same(24)).inner_margin(Margin::same(8)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.busy,egui::Button::new("+").frame(false)).on_hover_text("Joindre un fichier").clicked(){self.import();}
                    let w=(ui.available_width()-100.).max(80.);
                    ui.add_sized([w,36.],egui::TextEdit::multiline(&mut self.draft).frame(false).hint_text("Envoyer un message…").desired_rows(1));
                    if self.busy {
                        if ui.button("Arrêter").clicked(){self.cancel.store(true,Ordering::Relaxed);}
                    } else if ui.add_enabled(!self.loading && !self.draft.trim().is_empty(),egui::Button::new("↑").min_size(Vec2::splat(32.))).on_hover_text("Envoyer").clicked(){self.send(ctx);}
                });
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
                if self.busy {ui.horizontal(|ui|{ui.spinner();ui.label(format!("{} réfléchit…", self.store.provider.name()));});}
            });
        }
    }
}
impl eframe::App for Studio {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll(); self.side(ctx); self.header(ctx);
        if self.update.is_some() && self.page!=Page::Settings {
            egui::TopBottomPanel::top("update_banner").frame(Frame::new().fill(SURFACE).inner_margin(Margin::same(9))).show(ctx,|ui|self.update_controls(ui,ctx));
        }
        egui::CentralPanel::default().frame(Frame::new().fill(BG).inner_margin(Margin::same(20))).show(ctx, |ui| {
            match self.page {
                Page::Chat => self.chat(ui,ctx),
                Page::Build => self.build_page(ui,ctx),
                Page::Models => {
                    ui.heading(format!("Modèles — {} ({})", self.store.provider.name(),self.models.len()));
                    if !self.catalog_note.is_empty(){ui.label(&self.catalog_note);}
                    if !self.model_search.is_empty() && ui.button("Effacer le filtre").clicked(){self.model_search.clear();}
                    if self.store.provider == Provider::OpenCode { ui.label("Catalogue gratuit du client officiel."); }
                    else if self.store.provider.local_without_key(&self.store.custom_base) {ui.label("Catalogue du serveur local. Les modèles cloud peuvent utiliser un service distant.");} else { ui.label("Les modèles de ce fournisseur peuvent être payants. Vérifiez les tarifs avant d'envoyer un message."); }
                    if ui.button("Gérer les fournisseurs").clicked() { self.page = Page::Providers; }
                    if ui.button("Retour à la conversation").clicked() { self.page = Page::Chat; }
                    if ui.add_enabled(!self.busy&&!self.loading,egui::Button::new("Actualiser le catalogue")).clicked(){self.refresh(ctx);}
                    if self.loading{ui.spinner();}
                    ui.add(egui::TextEdit::singleline(&mut self.model_search).hint_text("Rechercher un modèle"));
                    if self.store.provider != Provider::OpenCode {
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut self.manual_model).hint_text("ID exact du modèle"));
                            if ui.add_enabled(!self.busy && !self.loading, egui::Button::new("Utiliser cet ID")).clicked() {
                                let id = self.manual_model.trim().to_owned();
                                if !id.is_empty() && id.len() <= 512 && !id.chars().any(char::is_whitespace) && !id.chars().any(char::is_control) {
                                    if !self.models.contains(&id) { self.models.push(id.clone()); }
                                    self.store.model = id; self.save();
                                }
                            }
                        });
                    }
                    egui::ScrollArea::vertical().max_height((ui.available_height()-100.).max(60.)).show(ui, |ui| {
                        for m in &self.models {
                            if !m.to_lowercase().contains(&self.model_search.to_lowercase()) {continue;}
                            let label=if self.unverified_models.contains(m){format!("{m} • catalogue non vérifié")}else{m.clone()};
                            if ui.add_enabled(!self.busy,egui::Button::new(label).selected(self.store.model==*m)).clicked(){self.store.model=m.clone();}
                        }
                    });
                    if !self.status.is_empty(){ui.label(&self.status);}
                    if self.store.provider == Provider::OpenCode && ui.button("Connexion OpenCode").clicked(){if let Err(e)=backend::login(){self.status=e;}}
                }
                Page::Providers => {
                    ui.heading("Fournisseurs d'intelligence artificielle");
                    ui.label("Les clés sont enregistrées dans le Gestionnaire d'identifiants Windows, jamais dans l'historique.");
                    ui.label("Les appels externes peuvent être facturés. Les abonnements web ne donnent pas automatiquement accès aux API.");
                    let mut provider = self.store.provider;
                    ui.add_enabled_ui(!self.busy && !self.loading, |ui| {
                        egui::ComboBox::from_id_salt("provider-settings").selected_text(provider.name()).show_ui(ui, |ui| {
                            for p in Provider::ALL {ui.selectable_value(&mut provider, p, p.name());}
                        });
                    });
                    self.set_provider(provider, ctx);
                    if self.store.provider == Provider::OpenCode {
                        ui.label("Modèles gratuits via le CLI officiel, soumis à ses quotas.");
                        if ui.button("Connexion OpenCode (terminal)").clicked() {
                            self.status=backend::login().err().unwrap_or_else(||"Terminez la connexion puis actualisez le catalogue.".into());
                        }
                    } else if self.store.provider == Provider::Ollama {
                        ui.label("Ollama local — aucune clé API requise.");
                        ui.label("API : http://127.0.0.1:11434");
                        ui.label("Démarrez Ollama, puis actualisez le catalogue. Les modèles installés sont récupérés automatiquement.");
                        ui.label("Les modèles cloud d'Ollama peuvent envoyer des données à un service distant.");
                    } else {
                        if self.store.provider == Provider::Custom {
                            ui.label("URL API compatible OpenAI (HTTPS distant ou HTTP local, avec /v1 si nécessaire)");
                            ui.add_enabled(!self.busy && !self.loading,egui::TextEdit::singleline(&mut self.custom_draft).hint_text("https://api.exemple.com/v1").desired_width(420.));
                            if ui.add_enabled(!self.busy && !self.loading,egui::Button::new("Enregistrer l'URL")).clicked() {
                                match Provider::Custom.base(&self.custom_draft) {
                                    Ok(base) => {
                                        self.store.custom_base=base; self.api_key.clear(); self.models.clear(); self.unverified_models.clear(); self.catalog_note.clear();
                                        self.store.model.clear(); self.manual_model.clear(); self.status.clear(); self.save();
                                        if provider.connected(&self.store.custom_base) {self.refresh(ctx);}
                                    }
                                    Err(e)=>self.status=e,
                                }
                            }
                        }
                        if let Ok(base) = provider.base(&self.store.custom_base) {ui.label(format!("API : {base}"));}
                        if provider.local_without_key(&self.store.custom_base){
                            ui.label("Connexion locale HTTP sans clé API. Aucun proxy ni redirection.");
                            ui.label("Pour Ollama, utilisez de préférence le fournisseur Ollama dédié.");
                        }else{
                        ui.label(if provider.connected(&self.store.custom_base) {"Clé enregistrée (validité à vérifier)"} else {"Aucune clé enregistrée"});
                        ui.label("Clé API personnelle");
                        ui.add_enabled(!self.busy && !self.loading,egui::TextEdit::singleline(&mut self.api_key).password(true).hint_text("Coller la clé API").desired_width(420.));
                        ui.horizontal(|ui| {
                            if ui.add_enabled(!self.busy && !self.loading && !self.api_key.trim().is_empty(),egui::Button::new("Enregistrer et charger les modèles")).clicked() {
                                match provider.save_key(&self.store.custom_base, &self.api_key) {
                                    Ok(())=>{self.api_key.clear(); self.models.clear(); self.unverified_models.clear(); self.catalog_note.clear(); self.unverified_models.clear(); self.catalog_note.clear(); self.store.model.clear(); self.save(); self.refresh(ctx);}
                                    Err(e)=>self.status=e,
                                }
                            }
                            if ui.add_enabled(!self.busy && !self.loading,egui::Button::new("Déconnecter / supprimer la clé")).clicked() {
                                match provider.delete_key(&self.store.custom_base) {
                                    Ok(())=>{self.api_key.clear(); self.models.clear(); self.unverified_models.clear(); self.catalog_note.clear(); self.unverified_models.clear(); self.catalog_note.clear(); self.store.model.clear(); self.status="Clé supprimée du Gestionnaire d'identifiants.".into(); self.save();}
                                    Err(e)=>self.status=e,
                                }
                            }
                        });
                        }
                    }
                    if ui.add_enabled(!self.busy && !self.loading,egui::Button::new("Actualiser le catalogue")).clicked(){self.refresh(ctx);}
                    if self.loading {ui.spinner();}
                    if ui.button("Choisir un modèle").clicked(){self.page=Page::Models;}
                    if ui.button("Retour au chat").clicked(){self.page=Page::Chat;}
                    if !self.status.is_empty(){ui.label(&self.status);}
                }
                Page::Prompts => {
                    ui.heading("Prompts");
                    for (title,prompt) in [("Expliquer du code","Explique ce code étape par étape :\n"),("Écrire un programme","Écris un programme en Rust qui "),("Résumer un texte","Résume ce texte en français :\n"),("Corriger une erreur","Aide-moi à corriger cette erreur :\n")] {
                        if ui.button(title).clicked(){self.draft=prompt.into();self.page=Page::Chat;}
                    }
                }
                Page::Documents => {
                    ui.heading("Documents");
                    ui.label("Importer un fichier texte ou source et l'envoyer avec votre prochain message. Le contenu sera transmis au fournisseur sélectionné.");
                    if ui.add_enabled(!self.busy,egui::Button::new("Importer un document")).clicked(){self.import();}
                }
                Page::Workspace => {
                    ui.heading("Workspace"); ui.label(format!("{} conversations locales",self.store.chats.iter().filter(|c|!c.messages.is_empty()).count()));
                    if ui.add_enabled(!self.busy,egui::Button::new("Nouveau chat")).clicked(){self.new_chat();}
                    if ui.button("Reprendre la conversation").clicked(){self.page=Page::Chat;}
                }
                Page::Settings => {
                    ui.heading("Paramètres");
                    ui.separator();
                    ui.label(RichText::new("Mises à jour").strong());
                    let mut enabled=self.store.auto_update.unwrap_or(true);
                    if ui.checkbox(&mut enabled,"Vérifier automatiquement au démarrage").changed(){self.store.auto_update=Some(enabled);self.save();}
                    if ui.add_enabled(!self.update_checking&&!self.update_downloading,egui::Button::new("Rechercher les mises à jour")).clicked(){self.check_update(ctx);}
                    self.update_controls(ui,ctx);
                    ui.separator();
                    ui.label("Open Chat Studio 0.4.3 — Windows x64");
                    ui.label("Moteurs : OpenCode CLI officiel et API HTTPS des fournisseurs sélectionnés. Les données de conversation sont enregistrées localement, et les prompts sont envoyés au fournisseur du modèle.");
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
        self.model_picker(ctx);
    }
}
impl Drop for Studio {fn drop(&mut self){self.cancel.store(true,Ordering::Relaxed);self.save();}}
fn short_label(s:&str,n:usize)->String{
    let mut chars=s.chars();
    let mut out:String=chars.by_ref().take(n).collect();
    if chars.next().is_some(){out.push('…');}
    out
}
fn main() -> eframe::Result<()> {
    eframe::run_native("Open Chat Studio", eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1280.,850.]).with_min_inner_size([850.,580.]),
        ..Default::default()
    }, Box::new(|cc| Ok(Box::new(Studio::new(cc)))))
}
