use eframe::egui::{self, Color32, RichText, TextureHandle, Vec2};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
use wotr_portrait_manager::{
    deploy::{self, DeploymentPlan, DeploymentRecord},
    explorer::Location,
    game, imaging,
    model::*,
    rename, scan, source_ops, storage,
};

mod game_gallery;
mod renaming;
mod source_manager;
mod viewer;
mod wheel;
use source_manager::SourceUi;

const GOLD: Color32 = Color32::from_rgb(219, 183, 115);
const MUTED: Color32 = Color32::from_rgb(153, 164, 177);
type Pixels = ([usize; 2], Vec<u8>, (u32, u32));
enum Event {
    Opened(Result<String, String>),
    Progress(String),
    Scanned(scan::ScanResult),
    GameScanned(game::Gallery),
    Planned(DeploymentPlan),
    Deployed(DeploymentRecord),
    Created(PathBuf),
    Editor(Pixels, CropRecipe, String),
    SourcePlanned(source_ops::Plan),
    RenamePreview(Box<rename::Plan>),
    Renamed(Option<Box<rename::Plan>>, Box<AppState>),
    SourceFinished(Box<source_ops::Record>, Box<AppState>),
    DirectoryLoaded(String, Result<Vec<PathBuf>, String>),
    DirectoryCreated(PathBuf),
    Error(String),
}
struct Editor {
    recipe: CropRecipe,
    name: String,
    texture: TextureHandle,
    dimensions: (u32, u32),
    slot: Slot,
}
pub struct PortraitApp {
    dir: PathBuf,
    state: AppState,
    _lock: fs::File,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    thumb_tx: mpsc::Sender<(String, PathBuf)>,
    thumb_rx: mpsc::Receiver<(String, Option<egui::ColorImage>)>,
    textures: HashMap<String, TextureHandle>,
    requested: HashSet<String>,
    busy: bool,
    scanning: bool,
    cancel: Arc<AtomicBool>,
    status: String,
    messages: Vec<String>,
    search: String,
    source_filter: String,
    quality: usize,
    selected: Option<String>,
    target: TargetSpec,
    queue: Vec<DeploymentRequest>,
    plan: Option<DeploymentPlan>,
    history: Vec<DeploymentRecord>,
    page: usize,
    editor: Option<Editor>,
    target_choices: Vec<String>,
    history_error: bool,
    confirm_undo: bool,
    show_paths: bool,
    install_text: String,
    data_text: String,
    source: SourceUi,
    rename_ui: renaming::RenameUi,
    game_ui: game_gallery::GameUi,
    loader: viewer::Loader,
    viewer: Option<viewer::Viewer>,
    view_request: Option<String>,
}
impl PortraitApp {
    fn open_location(&mut self, ctx: &egui::Context, location: Location) {
        self.job(ctx, "正在開啟檔案總管…", move || {
            Ok(Event::Opened(location.open().map_err(|e| format!("{e:#}"))))
        });
    }

    fn open_target(&mut self, ctx: &egui::Context, target: &TargetSpec) {
        match Location::target(&self.state.game_data, target) {
            Ok(location) => self.open_location(ctx, location),
            Err(e) => self.messages.push(e.to_string()),
        }
    }

    fn asset_location_button(&mut self, ui: &mut egui::Ui, asset: &PortraitAsset) {
        let (label, location) = if asset.is_original() {
            ("在檔案總管中顯示", Location::File(asset.path.clone()))
        } else {
            ("開啟資源目錄", Location::Folder(asset.path.clone()))
        };
        if ui
            .add_enabled(!self.busy && !self.source.blocked, egui::Button::new(label))
            .on_hover_text(asset.path.display().to_string())
            .clicked()
        {
            self.open_location(ui.ctx(), location);
        }
    }

    pub fn new(
        cc: &eframe::CreationContext<'_>,
        dir: PathBuf,
        state: AppState,
        lock: fs::File,
    ) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = Vec2::new(10.0, 9.0);
        style.spacing.button_padding = Vec2::new(12.0, 7.0);
        style.visuals.selection.bg_fill = Color32::from_rgb(86, 71, 45);
        style.visuals.selection.stroke.color = GOLD;
        style.visuals.panel_fill = Color32::from_rgb(23, 27, 33);
        style.visuals.window_fill = Color32::from_rgb(28, 33, 40);
        style
            .text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, egui::FontId::proportional(15.0));
        style
            .text_styles
            .insert(egui::TextStyle::Small, egui::FontId::proportional(12.0));
        cc.egui_ctx.set_style(style);
        let mut fonts = egui::FontDefinitions::default();
        if let Ok(data) = fs::read("C:/Windows/Fonts/msjh.ttc") {
            fonts
                .font_data
                .insert("cjk".into(), egui::FontData::from_owned(data).into());
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .push("cjk".into());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("cjk".into());
        }
        cc.egui_ctx.set_fonts(fonts);
        let (tx, rx) = mpsc::channel();
        let (thumb_tx, jobs) = mpsc::channel::<(String, PathBuf)>();
        let (done, thumb_rx) = mpsc::channel();
        let ctx = cc.egui_ctx.clone();
        std::thread::spawn(move || {
            while let Ok((key, path)) = jobs.recv() {
                let data = scan::preview_rgba(&path, 240)
                    .ok()
                    .map(|(size, rgba, _)| egui::ColorImage::from_rgba_unmultiplied(size, &rgba));
                if done.send((key, data)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        let install_text = state.game_install.to_string_lossy().to_string();
        let data_text = state.game_data.to_string_lossy().to_string();
        let mut app = Self {
            dir,
            state,
            _lock: lock,
            tx,
            rx,
            thumb_tx,
            thumb_rx,
            textures: HashMap::new(),
            requested: HashSet::new(),
            busy: false,
            scanning: false,
            cancel: Arc::new(AtomicBool::new(false)),
            status: "準備就緒".into(),
            messages: vec![],
            search: String::new(),
            source_filter: String::new(),
            quality: 0,
            selected: None,
            target: TargetSpec::default(),
            queue: vec![],
            plan: None,
            history: vec![],
            page: 0,
            editor: None,
            target_choices: vec![],
            history_error: false,
            confirm_undo: false,
            show_paths: false,
            install_text,
            data_text,
            source: SourceUi::default(),
            rename_ui: Default::default(),
            game_ui: Default::default(),
            loader: viewer::Loader::default(),
            viewer: None,
            view_request: None,
        };
        app.refresh_history();
        if let Err(e) = rename::recover(&app.dir, &mut app.state) {
            app.rename_ui.blocked = Some(format!("更名狀態待確認：{e:#}"));
            app.refresh_source_history();
            return app;
        }
        if let Err(e) = source_ops::sync_pending(&app.dir, &mut app.state) {
            app.messages.push(format!("來源操作狀態同步失敗：{e:#}"));
        }
        app.refresh_source_history();
        app.refresh_targets();
        if !app.state.sources.is_empty() {
            app.rescan(&cc.egui_ctx);
        }
        app
    }
    fn save(&mut self) {
        if let Err(e) = storage::write_json(&self.dir.join("state.json"), &self.state) {
            self.messages.push(format!("儲存設定失敗：{e:#}"));
        }
    }
    fn refresh_history(&mut self) {
        match deploy::records(&self.dir) {
            Ok(r) => {
                self.history = r;
                self.history_error = false;
            }
            Err(e) => {
                self.history_error = true;
                self.messages
                    .push(format!("操作紀錄無法讀取，部署已停用：{e:#}"));
            }
        }
    }
    fn refresh_targets(&mut self) {
        self.target_choices = scan::existing_targets(&self.state.game_data, self.target.kind);
    }
    fn job(
        &mut self,
        ctx: &egui::Context,
        status: &str,
        task: impl FnOnce() -> anyhow::Result<Event> + Send + 'static,
    ) {
        if self.busy || (self.source.blocked && !self.source.working) {
            self.messages.push("請先完成或恢復目前的來源操作".into());
            return;
        }
        self.busy = true;
        self.status = status.into();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let event = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(task)) {
                Ok(Ok(event)) => event,
                Ok(Err(e)) => Event::Error(format!("{e:#}")),
                Err(_) => Event::Error("背景工作意外中止；請檢查操作紀錄".into()),
            };
            let _ = tx.send(event);
            ctx.request_repaint();
        });
    }
    fn rescan(&mut self, ctx: &egui::Context) {
        if self.busy || self.source.blocked {
            return;
        }
        self.scanning = true;
        self.cancel.store(false, Ordering::Relaxed);
        let sources = self.state.sources.clone();
        let old = self.state.assets.clone();
        let cache = self.dir.join("thumbnails");
        let cancel = self.cancel.clone();
        let tx = self.tx.clone();
        self.job(ctx, "正在掃描來源…", move || {
            Ok(Event::Scanned(scan::scan(
                &sources,
                &old,
                &cache,
                &cancel,
                |p| {
                    let _ = tx.send(Event::Progress(p.to_string()));
                },
            )?))
        });
    }
    fn add_source(&mut self, path: PathBuf, ctx: &egui::Context) {
        if self.busy || self.source.blocked {
            return;
        }
        if let Err(e) = storage::ensure_safe_path(&path) {
            self.messages.push(e.to_string());
            return;
        }
        if !path.is_dir() {
            self.messages.push("來源目錄不存在".into());
            return;
        }
        let canonical = match fs::canonicalize(&path) {
            Ok(p) => p,
            Err(e) => {
                self.messages.push(e.to_string());
                return;
            }
        };
        if self.state.sources.iter().any(|s| {
            fs::canonicalize(&s.path)
                .ok()
                .is_some_and(|p| storage::path_key(&p) == storage::path_key(&canonical))
        }) {
            self.status = "此來源已加入".into();
            return;
        }
        self.state.sources.push(SourceRoot {
            id: uuid::Uuid::new_v4().to_string(),
            path,
        });
        self.save();
        self.rescan(ctx);
    }
    fn managed_source(&mut self) {
        let path = self.dir.join("library");
        if !self.state.sources.iter().any(|s| s.path == path) {
            self.state.sources.push(SourceRoot {
                id: "managed-library".into(),
                path,
            });
        }
    }
    fn select(&mut self, id: String) {
        if let Some(a) = self.state.assets.iter().find(|a| a.id == id) {
            self.target = self
                .state
                .mappings
                .iter()
                .find(|m| m.asset_id == id)
                .map(|m| m.target.clone())
                .unwrap_or_else(|| a.suggested.clone());
        }
        self.selected = Some(id);
        self.refresh_targets();
    }
    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.rx.try_recv() {
            if let Event::DirectoryLoaded(key, result) = event {
                self.source.tree_loading.remove(&key);
                self.source.tree.insert(key, result);
                continue;
            }
            if let Event::Progress(p) = event {
                self.status = p;
                continue;
            }
            self.busy = false;
            self.scanning = false;
            match event {
                Event::Opened(result) => {
                    self.status = result.as_deref().unwrap_or("無法開啟檔案總管").to_owned();
                    if let Some(view) = self.viewer.as_mut() {
                        view.notice = result.unwrap_or_else(|message| message);
                    } else if let Err(message) = result {
                        self.messages.push(message);
                    }
                }
                Event::GameScanned(result) => {
                    self.status = format!("遊戲資源 · {} 個目錄", result.entries.len());
                    self.game_ui.gallery = result;
                    self.game_ui.loaded = true;
                }
                Event::Scanned(result) => {
                    self.state.assets = result.assets;
                    self.state
                        .mappings
                        .retain(|m| self.state.assets.iter().any(|a| a.id == m.asset_id));
                    self.queue.retain_mut(|r| {
                        if let Some(a) = self.state.assets.iter().find(|a| a.id == r.asset.id) {
                            r.asset = a.clone();
                            true
                        } else {
                            false
                        }
                    });
                    self.source.tree.clear();
                    self.source
                        .selection
                        .retain(|id| self.state.assets.iter().any(|a| &a.id == id));
                    self.messages.extend(result.warnings);
                    self.status = format!("掃描完成 · {} 項資源", self.state.assets.len());
                    self.plan = None;
                    self.save();
                    if let Some(id) = self.selected.clone() {
                        self.select(id);
                    }
                }
                Event::Planned(plan) => {
                    self.status = format!("預覽完成 · {} 個檔案待寫入", plan.changes());
                    self.plan = Some(plan);
                }
                Event::Deployed(record) => {
                    self.game_ui.loaded = false;
                    self.status = record.message;
                    self.plan = None;
                    self.queue.clear();
                    self.refresh_history();
                    self.refresh_targets();
                    self.save();
                }
                Event::Created(path) => {
                    self.status = format!("已另存至 {}", path.display());
                    self.editor = None;
                    self.page = 0;
                    self.managed_source();
                    self.save();
                    self.rescan(ctx);
                }
                Event::Editor((size, rgba, dimensions), recipe, name) => {
                    let texture = ctx.load_texture(
                        "editor",
                        egui::ColorImage::from_rgba_unmultiplied(size, &rgba),
                        egui::TextureOptions::LINEAR,
                    );
                    self.editor = Some(Editor {
                        recipe,
                        name,
                        texture,
                        dimensions,
                        slot: Slot::Full,
                    });
                    self.page = 1;
                    self.status = "調整三個裁切框，再另存肖像組".into();
                }
                Event::SourcePlanned(plan) => {
                    self.source.preview = Some(plan);
                }
                Event::RenamePreview(plan) => {
                    self.status = "已完成更名預覽，請核對變更".into();
                    self.rename_ui.set_preview(plan);
                }
                Event::Renamed(plan, state) => self.finish_rename(ctx, plan, *state),
                Event::SourceFinished(record, state) => {
                    self.source_finished(*record, *state, ctx);
                }
                Event::DirectoryCreated(path) => {
                    self.source.tree.clear();
                    self.status = format!("已建立目錄：{}", path.display());
                }
                Event::DirectoryLoaded(..) => unreachable!(),
                Event::Error(e) => {
                    if self.rename_ui.handle_error(&self.dir, &e) {
                        self.plan = None;
                        self.status = "更名未完成".into();
                        continue;
                    }
                    self.source.working = false;
                    self.refresh_source_history();
                    self.status = "操作未完成".into();
                    self.messages.push(e);
                    self.refresh_history();
                }
                Event::Progress(_) => {}
            }
        }
        while let Ok((key, image)) = self.thumb_rx.try_recv() {
            if let Some(image) = image {
                if self.textures.len() >= 256
                    && let Some(old) = self.textures.keys().next().cloned()
                {
                    self.textures.remove(&old);
                    self.requested.remove(&old);
                }
                self.textures.insert(
                    key.clone(),
                    ctx.load_texture(key, image, egui::TextureOptions::LINEAR),
                );
            }
        }
    }
    fn texture(&mut self, path: &Path) -> Option<TextureHandle> {
        let stamp = fs::metadata(path)
            .ok()
            .map(|m| (m.len(), m.modified().ok()));
        let key = format!("{}:{stamp:?}", path.display());
        if let Some(t) = self.textures.get(&key) {
            return Some(t.clone());
        }
        if self.requested.insert(key.clone()) {
            let _ = self.thumb_tx.send((key, path.to_path_buf()));
        }
        None
    }
    fn open_editor(&mut self, path: PathBuf, recipe_path: Option<PathBuf>, ctx: &egui::Context) {
        self.job(ctx, "正在載入原圖…", move || {
            let recipe: CropRecipe = if let Some(r) = recipe_path {
                imaging::load_recipe(&r)?
            } else {
                CropRecipe {
                    original: path.clone(),
                    frames: [CropFrame::default(); 3],
                }
            };
            let name = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            Ok(Event::Editor(
                scan::preview_rgba(&recipe.original, 1600)?,
                recipe,
                name,
            ))
        });
    }
    fn choose_original(&mut self, ctx: &egui::Context) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("圖片", &["png", "jpg", "jpeg", "webp"])
            .pick_file()
        {
            self.open_editor(path, None, ctx);
        }
    }
    fn sources_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.manager_sources_panel(ui, ctx);
    }
    fn gallery(&mut self, ui: &mut egui::Ui) {
        let old_filter = (self.search.clone(), self.quality);
        ui.horizontal(|ui| {
            ui.heading("肖像圖庫");
            ui.add_space(12.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("搜尋名稱或路徑…")
                    .desired_width(220.0),
            );
            egui::ComboBox::from_id_salt("quality")
                .selected_text(["全部", "完整標準組", "需要檢查", "單張原圖"][self.quality])
                .show_ui(ui, |ui| {
                    for (i, name) in ["全部", "完整標準組", "需要檢查", "單張原圖"]
                        .iter()
                        .enumerate()
                    {
                        ui.selectable_value(&mut self.quality, i, *name);
                    }
                });
        });
        if old_filter != (self.search.clone(), self.quality) {
            self.clear_selection();
        }
        self.gallery_toolbar(ui);
        ui.add_space(12.0);
        let query = self.search.to_lowercase();
        let assets: Vec<_> = self
            .state
            .assets
            .iter()
            .filter(|a| {
                (self.source.folder.is_some()
                    || self.source_filter.is_empty()
                    || self.source_filter == a.source_id)
                    && self.source.folder.as_ref().is_none_or(|folder| {
                        if self.source.recursive {
                            source_ops::within(&a.path, folder)
                        } else {
                            a.path
                                .parent()
                                .is_some_and(|p| source_ops::key(p) == source_ops::key(folder))
                                || source_ops::key(&a.path) == source_ops::key(folder)
                        }
                    })
                    && (query.is_empty()
                        || a.label.to_lowercase().contains(&query)
                        || a.path.to_string_lossy().to_lowercase().contains(&query))
                    && match self.quality {
                        1 => !a.is_original() && a.issues().is_empty(),
                        2 => !a.issues().is_empty(),
                        3 => a.is_original(),
                        _ => true,
                    }
            })
            .cloned()
            .collect();
        let visible: Vec<String> = assets.iter().map(|a| a.id.clone()).collect();
        // A rename can remove a previously visible match from the active search.
        if !query.is_empty() {
            let shown: HashSet<_> = visible.iter().collect();
            self.source.selection.retain(|id| shown.contains(id));
            if self.selected.as_ref().is_some_and(|id| !shown.contains(id)) {
                self.selected = None;
            }
        }
        if !ui.ctx().wants_keyboard_input()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::A))
        {
            self.source.selection = visible.iter().cloned().collect();
        }
        if assets.is_empty() {
            ui.add_space(70.0);
            ui.vertical_centered(|ui| {
                ui.heading("讓每個角色，都有合適的肖像");
                ui.add_space(12.0);
                ui.label("加入來源目錄，或從單張圖片製作你的第一組肖像。");
            });
            return;
        }
        let columns = ((ui.available_width() / 170.0).floor() as usize).max(1);
        let rows = assets.len().div_ceil(columns);
        egui::ScrollArea::vertical()
            .id_salt("gallery-results")
            .auto_shrink([false, false])
            .show_rows(ui, 256.0, rows, |ui, range| {
                for row in range {
                    ui.horizontal(|ui| {
                        for asset in assets.iter().skip(row * columns).take(columns) {
                            let selected = self.source.selection.contains(&asset.id);
                            egui::Frame::new()
                                .fill(if selected {
                                    Color32::from_rgb(56, 49, 37)
                                } else {
                                    Color32::from_rgb(31, 37, 45)
                                })
                                .stroke(egui::Stroke::new(
                                    1.0_f32,
                                    if selected {
                                        GOLD
                                    } else {
                                        Color32::from_rgb(49, 57, 68)
                                    },
                                ))
                                .corner_radius(8)
                                .inner_margin(8)
                                .show(ui, |ui| {
                                    ui.with_layout(
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            ui.set_width(144.0);
                                            ui.set_min_height(240.0);
                                            let (rect, response) = ui.allocate_exact_size(
                                                Vec2::new(144.0, 184.0),
                                                egui::Sense::click_and_drag(),
                                            );
                                            if let Some(path) = &asset.thumbnail
                                                && let Some(tex) = self.texture(path)
                                            {
                                                let size = tex.size_vec2();
                                                let scale = (rect.width() / size.x)
                                                    .min(rect.height() / size.y);
                                                ui.painter().image(
                                                    tex.id(),
                                                    egui::Rect::from_center_size(
                                                        rect.center(),
                                                        size * scale,
                                                    ),
                                                    egui::Rect::from_min_max(
                                                        egui::Pos2::ZERO,
                                                        egui::pos2(1.0, 1.0),
                                                    ),
                                                    Color32::WHITE,
                                                );
                                            } else {
                                                ui.painter().text(
                                                    rect.center(),
                                                    egui::Align2::CENTER_CENTER,
                                                    "無預覽",
                                                    egui::FontId::proportional(14.0),
                                                    MUTED,
                                                );
                                            }
                                            self.asset_interaction(
                                                ui, response, &asset.id, &visible,
                                            );
                                            let name_response = ui
                                                .add(
                                                    egui::Label::new(
                                                        RichText::new(&asset.label).color(
                                                            if selected {
                                                                GOLD
                                                            } else {
                                                                Color32::WHITE
                                                            },
                                                        ),
                                                    )
                                                    .truncate()
                                                    .sense(egui::Sense::click_and_drag()),
                                                )
                                                .on_hover_text(asset.path.display().to_string());
                                            self.asset_interaction(
                                                ui,
                                                name_response,
                                                &asset.id,
                                                &visible,
                                            );
                                            let label = if !asset.online {
                                                "離線"
                                            } else if asset.is_original() {
                                                "原圖 · 可裁切"
                                            } else if asset.issues().is_empty() {
                                                "三尺寸完整"
                                            } else {
                                                "需檢查 · 查看詳情"
                                            };
                                            ui.label(RichText::new(label).small().color(MUTED));
                                        },
                                    );
                                });
                        }
                    });
                }
            });
        if let Some(id) = self.view_request.take()
            && let Some(index) = assets.iter().position(|a| a.id == id)
        {
            self.viewer = Some(viewer::Viewer::new(ui.ctx(), &self.loader, assets, index));
            ui.ctx().request_repaint();
        }
    }
    fn view_button(&mut self, ui: &mut egui::Ui, asset: &PortraitAsset) {
        if ui
            .add_enabled(
                !self.busy && !self.source.blocked,
                egui::Button::new("查看圖片"),
            )
            .clicked()
        {
            self.view_request = Some(asset.id.clone());
        }
    }
    fn details(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("圖片與用途");
        ui.add_space(10.0);
        let asset = self
            .selected
            .as_ref()
            .and_then(|id| self.state.assets.iter().find(|a| &a.id == id))
            .cloned();
        let Some(asset) = asset else {
            ui.label("選擇一項資源，檢查圖片並指定部署位置。");
            return;
        };
        ui.label(RichText::new(&asset.label).strong().color(GOLD));
        self.view_button(ui, &asset);
        self.rename_button(ui, rename::Item::Source(asset.path.clone()));
        self.asset_location_button(ui, &asset);
        ui.label(
            RichText::new(asset.path.display().to_string())
                .small()
                .color(MUTED),
        );
        for slot in Slot::ALL {
            if let Some(i) = &asset.slots[slot.index()] {
                ui.label(format!("{}  {} × {}", slot.name(), i.width, i.height));
            }
        }
        for issue in asset.issues() {
            ui.colored_label(Color32::from_rgb(235, 177, 110), issue);
        }
        ui.add_space(8.0);
        ui.add_enabled_ui(!self.busy && asset.online, |ui| {
            if asset.is_original() {
                if ui.button("裁切製作三張肖像").clicked() {
                    self.open_editor(asset.path.clone(), None, ctx);
                }
            } else {
                if asset.path.join("recipe.json").is_file()
                    && ui.button("重新編輯，另存新版").clicked()
                {
                    self.open_editor(
                        asset.path.clone(),
                        Some(asset.path.join("recipe.json")),
                        ctx,
                    );
                }
                if ui
                    .button("另存 PNG 格式副本")
                    .on_hover_text("保留目前尺寸，修正副檔名與實際格式不符的圖片")
                    .clicked()
                {
                    let dir = self.dir.clone();
                    let asset = asset.clone();
                    self.job(ctx, "正在另存 PNG…", move || {
                        Ok(Event::Created(imaging::normalize_asset(&dir, &asset)?))
                    });
                }
                if ui.button("選擇原圖重新製作／補齊").clicked() {
                    self.choose_original(ctx);
                }
            }
        });
        if asset.is_original() {
            return;
        }
        ui.separator();
        let old_kind = self.target.kind;
        egui::ComboBox::from_id_salt("target-kind")
            .selected_text(self.target.kind.label())
            .show_ui(ui, |ui| {
                for kind in TargetKind::ALL {
                    ui.selectable_value(&mut self.target.kind, kind, kind.label());
                }
            });
        if old_kind != self.target.kind {
            self.refresh_targets();
        }
        ui.label(if self.target.kind == TargetKind::General {
            "肖像資料夾名稱"
        } else {
            "遊戲實際使用的角色名稱"
        });
        ui.text_edit_singleline(&mut self.target.name);
        if !self.target_choices.is_empty() {
            egui::ComboBox::from_id_salt("existing-roles")
                .selected_text("從現有遊戲目錄選擇…")
                .show_ui(ui, |ui| {
                    for name in &self.target_choices {
                        ui.selectable_value(&mut self.target.name, name.clone(), name);
                    }
                });
        }
        if self.target.kind != TargetKind::General {
            ui.label(
                RichText::new(
                    "英文素材名不會自動翻譯；請配對遊戲產生的名稱。只替換角色根目錄圖片。",
                )
                .small()
                .color(MUTED),
            );
        }
        match deploy::target_path(&self.state.game_data, &self.target) {
            Ok(p) => {
                ui.label(RichText::new(p.display().to_string()).small().color(GOLD));
                if ui
                    .button("開啟遊戲目標目錄")
                    .on_hover_text(p.display().to_string())
                    .clicked()
                {
                    self.open_target(ctx, &self.target.clone());
                }
            }
            Err(e) => {
                ui.colored_label(Color32::LIGHT_RED, e.to_string());
            }
        }
        if ui
            .add_enabled(
                !self.busy && asset.online,
                egui::Button::new("＋ 加入待部署清單").fill(Color32::from_rgb(83, 66, 38)),
            )
            .clicked()
        {
            match deploy::target_path(&self.state.game_data, &self.target) {
                Ok(_) => {
                    self.queue.push(DeploymentRequest {
                        asset: asset.clone(),
                        target: self.target.clone(),
                        conflict: Conflict::Skip,
                    });
                    self.plan = None;
                    self.state.mappings.retain(|m| m.asset_id != asset.id);
                    self.state.mappings.push(Mapping {
                        asset_id: asset.id,
                        target: self.target.clone(),
                    });
                    self.save();
                    self.status = "已加入待部署清單；尚未寫入遊戲目錄".into();
                }
                Err(e) => self.messages.push(e.to_string()),
            }
        }
    }
    fn deployment_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("部署預覽");
        ui.label("檢查目標與覆寫策略，再預覽實際變更。相同目標只能指定一組圖片。");
        ui.add_space(12.0);
        if self.history_error
            || self
                .history
                .iter()
                .any(|r| deploy::needs_recovery(&r.status))
        {
            ui.colored_label(
                Color32::LIGHT_RED,
                "有未完成操作或紀錄錯誤；請先到操作紀錄處理。",
            );
        }
        let mut remove = None;
        let mut open_target = None;
        let mut changed = false;
        egui::ScrollArea::vertical()
            .id_salt("queue-scroll")
            .max_height(220.0)
            .show(ui, |ui| {
                for (index, request) in self.queue.iter_mut().enumerate() {
                    ui.push_id(index, |ui| {
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(&request.asset.label).strong());
                                ui.label("→");
                                ui.label(request.target.kind.label());
                                changed |= ui
                                    .add_enabled(
                                        !self.busy,
                                        egui::TextEdit::singleline(&mut request.target.name)
                                            .desired_width(150.0),
                                    )
                                    .changed();
                                ui.add_enabled_ui(!self.busy, |ui| {
                                    changed |= ui
                                        .selectable_value(
                                            &mut request.conflict,
                                            Conflict::Skip,
                                            "衝突時跳過整組",
                                        )
                                        .changed();
                                    changed |= ui
                                        .selectable_value(
                                            &mut request.conflict,
                                            Conflict::Overwrite,
                                            "備份後覆寫",
                                        )
                                        .changed();
                                    if ui.small_button("開啟遊戲目標目錄").clicked() {
                                        open_target = Some(request.target.clone());
                                    }
                                    if ui.small_button("移除").clicked() {
                                        remove = Some(index);
                                    }
                                });
                            });
                        });
                    });
                }
            });
        if let Some(target) = open_target {
            self.open_target(ctx, &target);
        }
        if let Some(i) = remove {
            self.queue.remove(i);
            changed = true;
        }
        if changed {
            self.plan = None;
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !self.busy && !self.queue.is_empty(),
                    egui::Button::new("產生／更新預覽"),
                )
                .clicked()
            {
                let root = self.state.game_data.clone();
                let requests = self.queue.clone();
                self.plan = None;
                self.job(ctx, "正在驗證圖片與目標…", move || {
                    Ok(Event::Planned(deploy::plan(&root, &requests)?))
                });
            }
            let enabled = !self.busy
                && !self.history_error
                && !self
                    .history
                    .iter()
                    .any(|r| deploy::needs_recovery(&r.status))
                && self.plan.as_ref().is_some_and(|p| p.changes() > 0);
            if ui
                .add_enabled(
                    enabled,
                    egui::Button::new("套用已預覽的變更").fill(Color32::from_rgb(83, 66, 38)),
                )
                .clicked()
                && let Some(plan) = self.plan.clone()
            {
                let dir = self.dir.clone();
                self.job(ctx, "正在備份並套用…", move || {
                    Ok(Event::Deployed(deploy::execute(&dir, &plan)?))
                });
            }
        });
        ui.label(
            RichText::new("來源保持不變。預覽後檔案若有變更，工具會停止套用並要求重新預覽。")
                .small()
                .color(MUTED),
        );
        if let Some(plan) = self.plan.clone() {
            ui.separator();
            for warning in &plan.warnings {
                ui.colored_label(GOLD, warning);
            }
            egui::ScrollArea::vertical()
                .id_salt("plan-scroll")
                .show(ui, |ui| {
                    for file in &plan.files {
                        ui.label(RichText::new(file.action.label()).strong().color(GOLD));
                        ui.horizontal(|ui| {
                            for (label, path) in [
                                ("來源圖片", file.source.as_ref()),
                                ("目前目標", file.before.as_ref().map(|_| &file.dest)),
                            ] {
                                if let Some(path) = path {
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(label).small().color(MUTED));
                                        if let Some(texture) = self.texture(path) {
                                            let size = texture.size_vec2();
                                            ui.image((texture.id(), size * (90.0 / size.y)));
                                        } else {
                                            ui.label("載入中…");
                                        }
                                    });
                                }
                            }
                        });
                        if let Some(source) = &file.source {
                            ui.label(format!("來源：{}", source.display()));
                        }
                        ui.label(format!("目標：{}", file.dest.display()));
                        ui.separator();
                    }
                });
        } else if self.queue.is_empty() {
            ui.add_space(30.0);
            ui.label("從圖庫選擇圖片並加入待部署清單。");
        }
    }
    fn editor_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("肖像裁切室");
        let Some(editor) = &mut self.editor else {
            ui.label("選擇單張圖片，分別調整全身、對話及小尺寸肖像。");
            if ui
                .add_enabled(!self.busy, egui::Button::new("開啟原圖"))
                .clicked()
            {
                self.choose_original(ctx);
            }
            return;
        };
        let mut save = false;
        ui.add_enabled_ui(!self.busy, |ui| {
            ui.horizontal(|ui| {
                ui.label("名稱");
                ui.text_edit_singleline(&mut editor.name);
                if ui.button("另存三尺寸肖像組").clicked() {
                    save = true;
                }
            });
            ui.horizontal(|ui| {
                for slot in Slot::ALL {
                    ui.selectable_value(&mut editor.slot, slot, slot.name());
                }
            });
            let mut frame = editor.recipe.frames[editor.slot.index()];
            ui.horizontal(|ui| {
                ui.add(egui::Slider::new(&mut frame.zoom, 1.0..=10.0).text("放大"));
                if ui.button("置中重設").clicked() {
                    frame = CropFrame::default();
                }
                ui.label("點擊／拖曳調整中心，滾輪調整倍率");
            });
            ui.horizontal_top(|ui| {
                let available = Vec2::new(
                    (ui.available_width() - 280.0).max(250.0),
                    (ui.available_height() - 30.0).max(250.0),
                );
                let size = editor.texture.size_vec2();
                let scale = (available.x / size.x).min(available.y / size.y);
                let shown = size * scale;
                let response = ui.add(
                    egui::Image::new((editor.texture.id(), shown))
                        .sense(egui::Sense::click_and_drag()),
                );
                if response.hovered() && response.enabled() {
                    let steps = wheel::steps(ui);
                    if steps != 0.0 {
                        wheel::crop(&mut frame, steps);
                        ctx.request_repaint();
                    }
                }
                if (response.clicked() || response.dragged())
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    frame.x =
                        ((pos.x - response.rect.left()) / response.rect.width()).clamp(0.0, 1.0);
                    frame.y =
                        ((pos.y - response.rect.top()) / response.rect.height()).clamp(0.0, 1.0);
                }
                let (x, y, w, h) = imaging::crop_rect(editor.dimensions, editor.slot, frame);
                let (iw, ih) = (editor.dimensions.0 as f32, editor.dimensions.1 as f32);
                let min =
                    response.rect.min + Vec2::new(x as f32 / iw * shown.x, y as f32 / ih * shown.y);
                let rect = egui::Rect::from_min_size(
                    min,
                    Vec2::new(w as f32 / iw * shown.x, h as f32 / ih * shown.y),
                );
                ui.painter().rect_stroke(
                    rect,
                    0,
                    egui::Stroke::new(3.0_f32, GOLD),
                    egui::StrokeKind::Inside,
                );
                editor.recipe.frames[editor.slot.index()] = frame;
                ui.vertical(|ui| {
                    ui.label(RichText::new("即時預覽").color(GOLD));
                    for slot in Slot::ALL {
                        let (x, y, w, h) = imaging::crop_rect(
                            editor.dimensions,
                            slot,
                            editor.recipe.frames[slot.index()],
                        );
                        let (tw, th) = slot.size();
                        let uv = egui::Rect::from_min_max(
                            egui::pos2(x as f32 / iw, y as f32 / ih),
                            egui::pos2((x + w) as f32 / iw, (y + h) as f32 / ih),
                        );
                        let height = if slot == Slot::Full { 180.0 } else { 120.0 };
                        ui.add(
                            egui::Image::new((
                                editor.texture.id(),
                                Vec2::new(height * tw as f32 / th as f32, height),
                            ))
                            .uv(uv),
                        );
                        ui.label(format!("{}  {tw} × {th}", slot.name()));
                        if w < tw || h < th {
                            ui.colored_label(GOLD, "原圖解析度不足，輸出將放大");
                        }
                    }
                });
            });
        });
        if save {
            let dir = self.dir.clone();
            let recipe = editor.recipe.clone();
            let name = editor.name.clone();
            self.job(ctx, "正在輸出 PNG 與裁切設定…", move || {
                Ok(Event::Created(imaging::create_portrait(
                    &dir, &name, &recipe,
                )?))
            });
        }
    }
    fn history_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("操作紀錄與還原");
        ui.label("備份依批次保存，從最近一次部署逐次還原。外部改動的圖片不會被直接覆蓋。");
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!self.busy, egui::Button::new("重新讀取紀錄"))
                .clicked()
            {
                self.refresh_history();
            }
            if ui
                .add_enabled(
                    !self.busy
                        && self
                            .history
                            .iter()
                            .any(|r| r.status == deploy::Status::Committed),
                    egui::Button::new("還原最近部署…"),
                )
                .clicked()
            {
                self.confirm_undo = true;
            }
        });
        let mut recover_id = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for record in &self.history {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("{} · {:?}", record.id, record.status)).color(GOLD),
                    );
                    ui.label(&record.message);
                    ui.label(format!(
                        "{} 個圖片 · {}",
                        record.files.len(),
                        record.root.display()
                    ));
                    if deploy::needs_recovery(&record.status)
                        && ui
                            .add_enabled(!self.busy, egui::Button::new("恢復此未完成操作"))
                            .clicked()
                    {
                        recover_id = Some(record.id.clone());
                    }
                    ui.collapsing("檔案明細", |ui| {
                        for file in &record.files {
                            ui.label(file.planned.dest.display().to_string());
                        }
                    });
                });
            }
        });
        if let Some(id) = recover_id {
            let dir = self.dir.clone();
            self.job(ctx, "正在恢復未完成操作…", move || {
                Ok(Event::Deployed(deploy::recover(&dir, &id)?))
            });
        }
    }
    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.show_paths {
            let mut open = true;
            egui::Window::new("遊戲路徑設定").open(&mut open).resizable(true).default_width(650.0).show(ctx, |ui| {
                ui.add_enabled_ui(!self.busy && !self.source.blocked, |ui| {
                    ui.label("遊戲安裝目錄（含 Wrath.exe；用於提供 Mods 來源候選）"); ui.text_edit_singleline(&mut self.install_text);
                    if ui.button("選擇遊戲安裝目錄").clicked() && let Some(p) = rfd::FileDialog::new().pick_folder() { self.install_text = p.display().to_string(); }
                    ui.label("遊戲使用者資料目錄（Portraits 的上一層）"); ui.text_edit_singleline(&mut self.data_text);
                    if ui.button("選擇遊戲資料目錄").clicked() && let Some(p) = rfd::FileDialog::new().pick_folder() { self.data_text = p.display().to_string(); }
                    if ui.button("儲存路徑").clicked() {
                        let root = PathBuf::from(&self.data_text); let install = PathBuf::from(&self.install_text);
                        match storage::ensure_safe_path(&root).and_then(|_| storage::ensure_safe_path(&install)) {
                            Ok(()) => { self.game_ui=Default::default(); self.state.game_data = root; self.state.game_install = install; self.plan = None; self.save(); self.refresh_targets(); self.show_paths = false; },
                            Err(e) => self.messages.push(e.to_string()),
                        }
                    }
                });
                ui.label(RichText::new("工具不修改 Mod DLL 或設定；指定角色功能需由遊戲中的 CustomNpcPortraits 啟用。").small().color(MUTED));
            });
            if !open {
                self.show_paths = false;
            }
        }
        if self.confirm_undo {
            egui::Window::new("還原最近部署")
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label("將還原該批覆寫前圖片，並移除該批新增圖片。來源圖庫保持不變。");
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!self.busy, egui::Button::new("確認還原"))
                            .clicked()
                        {
                            self.confirm_undo = false;
                            let dir = self.dir.clone();
                            self.job(ctx, "正在還原…", move || {
                                Ok(Event::Deployed(deploy::undo_latest(&dir)?))
                            });
                        }
                        if ui.button("取消").clicked() {
                            self.confirm_undo = false;
                        }
                    });
                });
        }
        if !self.messages.is_empty() {
            egui::Window::new("操作訊息")
                .default_width(650.0)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(300.0)
                        .show(ui, |ui| {
                            for m in &self.messages {
                                ui.label(m);
                                ui.separator();
                            }
                        });
                    if ui.button("關閉訊息").clicked() {
                        self.messages.clear();
                    }
                });
        }
    }
}
impl eframe::App for PortraitApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        if let Some(viewer) = &mut self.viewer {
            let (close, open) = viewer.show(ctx, &self.loader, self.busy);
            if close {
                self.viewer = None;
                ctx.request_repaint();
            }
            if let Some(location) = open {
                self.open_location(ctx, location);
            }
            return;
        }
        if self.busy {
            ctx.request_repaint_after(Duration::from_millis(100));
            if ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.messages
                    .push("請等待背景操作完成；掃描可先取消。".into());
            }
        }
        if self.rename_ui.blocked.is_some() {
            self.retry_rename_panel(ctx);
            return;
        }
        self.rename_shortcut(ctx);
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("WotR").size(27.0).strong().color(GOLD));
                ui.label(RichText::new("肖像工坊").size(22.0));
                ui.spacing_mut().button_padding.x = 7.;
                ui.spacing_mut().item_spacing.x = 5.;
                for (i, name) in [
                    (0, "資源圖庫"),
                    (5, "遊戲資源"),
                    (1, "裁切製作"),
                    (2, "部署清單"),
                    (3, "部署紀錄"),
                    (4, "來源紀錄"),
                ] {
                    ui.selectable_value(
                        &mut self.page,
                        i,
                        if i == 2 {
                            format!("{} ({})", name, self.queue.len())
                        } else {
                            name.to_string()
                        },
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(!self.busy && !self.source.blocked, |ui| {
                        ui.menu_button("開啟目錄 ▾", |ui| {
                            for (index, (label, location)) in
                                Location::shortcuts(&self.state).into_iter().enumerate()
                            {
                                if index == 3 {
                                    ui.separator();
                                }
                                if ui
                                    .button(label)
                                    .on_hover_text(location.path().display().to_string())
                                    .clicked()
                                {
                                    ui.close();
                                    self.open_location(ctx, location);
                                }
                            }
                        });
                    });
                });
            });
            ui.add_space(6.0);
        });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if self.busy {
                    ui.spinner();
                }
                ui.add(
                    egui::Label::new(RichText::new(&self.status).small().color(MUTED)).truncate(),
                )
                .on_hover_text(&self.status);
                if self.scanning && ui.button("取消掃描").clicked() {
                    self.cancel.store(true, Ordering::Relaxed);
                }
                if self.source.working && self.busy && ui.button("在安全階段暫停").clicked()
                {
                    self.cancel.store(true, Ordering::Relaxed);
                }
            });
        });
        if self.page == 0 {
            egui::SidePanel::left("sources")
                .default_width(230.0)
                .min_width(210.0)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.sources_panel(ui, ctx));
                });
            egui::SidePanel::right("details")
                .default_width(300.0)
                .min_width(270.0)
                .show(ctx, |ui| {
                    ui.add_enabled_ui(!self.busy && !self.source.blocked, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| self.details(ui, ctx));
                    });
                });
        }
        if self.page == 5 {
            self.game_gallery(ctx);
            self.dialogs(ctx);
            self.rename_dialog(ctx);
            return;
        }
        egui::CentralPanel::default().show(ctx, |ui| match self.page {
            0 => self.gallery(ui),
            1 => {
                ui.add_enabled_ui(!self.source.blocked, |ui| self.editor_page(ui, ctx));
            }
            2 => {
                ui.add_enabled_ui(!self.source.blocked, |ui| self.deployment_page(ui, ctx));
            }
            3 => {
                ui.add_enabled_ui(!self.source.blocked, |ui| self.history_page(ui, ctx));
            }
            _ => self.source_history_page(ui, ctx),
        });
        self.dialogs(ctx);
        self.source_dialogs(ctx);
        self.rename_dialog(ctx);
    }
}
