use super::*;
use source_ops::{NameChoice, Operation, Request, Scope};

pub(super) struct SourceUi {
    before_open: Option<BeforeOpen>,
    pub selection: HashSet<String>,
    anchor: Option<String>,
    pub folder: Option<PathBuf>,
    pub recursive: bool,
    pub tree: HashMap<String, Result<Vec<PathBuf>, String>>,
    pub tree_loading: HashSet<String>,
    expanded: HashSet<String>,
    pub preview: Option<source_ops::Plan>,
    requests: Vec<Request>,
    destination: Option<PathBuf>,
    choices: HashMap<String, (u8, String)>,
    dirty: bool,
    pub working: bool,
    pub blocked: bool,
    history: Vec<source_ops::Record>,
    new_folder: Option<PathBuf>,
    folder_name: String,
    confirm_undo: bool,
}
impl Default for SourceUi {
    fn default() -> Self {
        Self {
            before_open: None,
            selection: HashSet::new(),
            anchor: None,
            folder: None,
            recursive: true,
            tree: HashMap::new(),
            tree_loading: HashSet::new(),
            expanded: HashSet::new(),
            preview: None,
            requests: vec![],
            destination: None,
            choices: HashMap::new(),
            dirty: false,
            working: false,
            blocked: false,
            history: vec![],
            new_folder: None,
            folder_name: String::new(),
            confirm_undo: false,
        }
    }
}
#[derive(Clone)]
struct DragAssets(Vec<String>);

// A double-click's first click has already run the ordinary single-selection path.
struct BeforeOpen {
    id: String,
    selection: HashSet<String>,
    anchor: Option<String>,
    selected: Option<String>,
    target: TargetSpec,
}

/// Kept separate from pointer handling so the keyboard selection contract is testable.
fn select_range(
    selection: &mut HashSet<String>,
    anchor: &mut Option<String>,
    id: &str,
    visible: &[String],
    ctrl: bool,
    shift: bool,
) {
    if shift {
        let range = anchor
            .as_ref()
            .and_then(|a| visible.iter().position(|v| v == a))
            .zip(visible.iter().position(|v| v == id));
        if let Some((a, b)) = range {
            if !ctrl {
                selection.clear();
            }
            selection.extend(visible[a.min(b)..=a.max(b)].iter().cloned());
            return;
        }
    }
    if !ctrl {
        selection.clear();
    }
    if ctrl && selection.contains(id) {
        selection.remove(id);
    } else {
        selection.insert(id.into());
    }
    *anchor = Some(id.into());
}
impl PortraitApp {
    pub(super) fn clear_selection(&mut self) {
        self.source.before_open = None;
        self.source.selection.clear();
        self.source.anchor = None;
        self.selected = None;
    }
    fn remember_selection(&mut self, id: &str) {
        self.source.before_open = (self.source.selection.len() > 1).then(|| BeforeOpen {
            id: id.to_owned(),
            selection: self.source.selection.clone(),
            anchor: self.source.anchor.clone(),
            selected: self.selected.clone(),
            target: self.target.clone(),
        });
    }

    fn restore_selection(&mut self, id: &str) {
        if let Some(before) = self
            .source
            .before_open
            .take()
            .filter(|before| before.id == id)
        {
            self.source.selection = before.selection;
            self.source.anchor = before.anchor;
            self.selected = before.selected;
            self.target = before.target;
            self.refresh_targets();
        }
    }
    fn source_scope(&self) -> Scope {
        Scope::new(&self.dir, &self.state.sources)
    }
    fn selection_issue(&self) -> Option<&'static str> {
        let scope = self.source_scope();
        for a in self
            .state
            .assets
            .iter()
            .filter(|a| self.source.selection.contains(&a.id))
        {
            if !a.online {
                return Some("選取包含離線資源，請先重新連線並掃描。");
            }
            if scope
                .roots
                .iter()
                .any(|r| source_ops::within(&r.path, &a.path))
            {
                return Some("選取包含來源根目錄或其他來源入口，不能搬移或回收。");
            }
            if scope.internal(&a.path) || source_ops::within(&scope.app, &a.path) {
                return Some("選取包含程式內部資料區，不能操作。");
            }
        }
        None
    }
    pub(super) fn source_ready(&self) -> bool {
        !self.busy
            && !self.source.blocked
            && !self.history_error
            && !self
                .history
                .iter()
                .any(|r| deploy::needs_recovery(&r.status))
    }
    pub(super) fn refresh_source_history(&mut self) {
        match source_ops::records(&self.dir) {
            Ok(records) => {
                self.source.blocked = records.iter().any(|r| r.pending() || !r.synced);
                self.source.history = records;
            }
            Err(e) => {
                self.source.blocked = true;
                self.messages.push(format!("來源操作紀錄無法讀取：{e:#}"));
            }
        }
    }
    fn browse_folder(&mut self, source_id: &str, path: Option<PathBuf>) {
        if self.source_filter != source_id || self.source.folder != path {
            self.clear_selection();
        }
        self.source_filter = source_id.into();
        self.source.folder = path;
    }
    pub(super) fn manager_sources_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("資源來源");
        ui.label(
            RichText::new("選取目錄瀏覽，拖放資源整理位置")
                .small()
                .color(MUTED),
        );
        ui.add_enabled_ui(self.source_ready(), |ui| {
            if ui.button("＋ 加入來源目錄").clicked()
                && let Some(p) = rfd::FileDialog::new().pick_folder()
            {
                self.add_source(p, ctx);
            }
            if ui.button("重新掃描全部來源").clicked() {
                self.source.tree.clear();
                self.rescan(ctx);
            }
        });
        ui.separator();
        if ui
            .selectable_label(
                self.source_filter.is_empty(),
                format!("全部資源 ({})", self.state.assets.len()),
            )
            .clicked()
        {
            self.browse_folder("", None);
        }
        let sources = self.state.sources.clone();
        let mut remove = None;
        for source in &sources {
            self.tree_node(ui, ctx, &source.path, &source.id, true, 0);
            if ui
                .small_button("取消此來源索引")
                .on_hover_text("僅移除來源索引，保留原始檔案")
                .clicked()
                && self.source_ready()
            {
                remove = Some(source.id.clone());
            }
        }
        if let Some(id) = remove {
            self.state.sources.retain(|s| s.id != id);
            self.state.assets.retain(|a| a.source_id != id);
            self.state
                .mappings
                .retain(|m| self.state.assets.iter().any(|a| a.id == m.asset_id));
            self.queue.retain(|r| r.asset.source_id != id);
            self.plan = None;
            self.browse_folder("", None);
            self.save();
        }
        if sources.is_empty()
            && ui
                .add_enabled(self.source_ready(), egui::Button::new("加入遊戲 Mods 目錄"))
                .clicked()
        {
            self.add_source(self.state.game_install.join("Mods"), ctx);
        }
        ui.separator();
        if ui
            .add_enabled(self.source_ready(), egui::Button::new("單張原圖製作肖像"))
            .clicked()
        {
            self.choose_original(ctx);
        }
        if ui
            .add_enabled(self.source_ready(), egui::Button::new("遊戲路徑設定"))
            .clicked()
        {
            self.show_paths = true;
        }
        if self.source.blocked {
            ui.colored_label(GOLD, "有未完成的來源操作，請到「來源紀錄」處理。");
            if ui.button("開啟來源紀錄").clicked() {
                self.page = 4;
            }
        }
        ui.label(
            RichText::new("移動與回收會變更原始素材；取消來源索引不會刪除檔案。")
                .small()
                .color(MUTED),
        );
    }
    fn tree_node(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        path: &Path,
        source_id: &str,
        root: bool,
        depth: usize,
    ) {
        if depth > 64 {
            ui.label("目錄層級過深，請另加入來源");
            return;
        }
        let key = source_ops::key(path);
        let expanded = self.source.expanded.contains(&key);
        let name = if root && source_id == "managed-library" {
            "我的製作".to_string()
        } else {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string()
        };
        let mut drop_ids = None;
        ui.horizontal(|ui| {
            if ui
                .small_button(if expanded { "−" } else { "+" })
                .on_hover_text(if expanded {
                    "收合子目錄"
                } else {
                    "展開子目錄"
                })
                .clicked()
            {
                if expanded {
                    self.source.expanded.remove(&key);
                } else {
                    self.source.expanded.insert(key.clone());
                }
            }
            let response = ui
                .selectable_label(
                    self.source
                        .folder
                        .as_ref()
                        .is_some_and(|p| source_ops::key(p) == key)
                        && self.source_filter == source_id,
                    name,
                )
                .on_hover_text(path.display().to_string());
            if response.clicked() {
                self.browse_folder(source_id, Some(path.into()));
            }
            if self.source_ready() {
                if response.dnd_hover_payload::<DragAssets>().is_some() {
                    ui.painter().rect_stroke(
                        response.rect,
                        3.0,
                        egui::Stroke::new(2.0_f32, GOLD),
                        egui::StrokeKind::Inside,
                    );
                }
                if let Some(payload) = response.dnd_release_payload::<DragAssets>() {
                    drop_ids = Some(payload.0.clone());
                }
            }
            response.context_menu(|ui| {
                if !root && self.rename_button(ui, rename::Item::Source(path.into())) {
                    ui.close();
                }
                if ui
                    .add_enabled(
                        !self.busy && !self.source.blocked,
                        egui::Button::new("在檔案總管開啟"),
                    )
                    .clicked()
                {
                    self.open_location(ctx, Location::Folder(path.to_owned()));
                    ui.close();
                }
                if ui
                    .add_enabled(self.source_ready(), egui::Button::new("建立子目錄…"))
                    .clicked()
                {
                    self.source.new_folder = Some(path.into());
                    self.source.folder_name.clear();
                    ui.close();
                }
                if ui.button("重新讀取子目錄").clicked() {
                    self.source.tree.remove(&key);
                    ui.close();
                }
            });
        });
        if let Some(ids) = drop_ids {
            self.begin_source_plan(ids, Some(path.into()), ctx);
        }
        if self.source.expanded.contains(&key) {
            if !self.source.tree.contains_key(&key) && self.source.tree_loading.insert(key.clone())
            {
                let scope = self.source_scope();
                let path = path.to_path_buf();
                let tx = self.tx.clone();
                let ctx = ctx.clone();
                let key = key.clone();
                std::thread::spawn(move || {
                    let result = scope.directories(&path).map_err(|e| format!("{e:#}"));
                    let _ = tx.send(Event::DirectoryLoaded(key, result));
                    ctx.request_repaint();
                });
            }
            let children = self.source.tree.get(&key).cloned();
            ui.indent(&key, |ui| match children {
                Some(Ok(children)) => {
                    for child in children {
                        self.tree_node(ui, ctx, &child, source_id, false, depth + 1);
                    }
                }
                Some(Err(error)) => {
                    ui.colored_label(GOLD, error);
                }
                None => {
                    ui.label("讀取目錄…");
                }
            });
        }
    }
    pub(super) fn gallery_toolbar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal_wrapped(|ui| {
            if ui
                .checkbox(&mut self.source.recursive, "包含子目錄")
                .changed()
            {
                self.clear_selection();
            }
            ui.label(format!("已選 {} 項", self.source.selection.len()));
            let enabled = self.source_ready()
                && !self.source.selection.is_empty()
                && self.selection_issue().is_none();
            if ui
                .add_enabled(enabled, egui::Button::new("移動到…"))
                .clicked()
            {
                self.pick_move(&ctx);
            }
            if ui
                .add_enabled(enabled, egui::Button::new("移到資源回收筒…"))
                .clicked()
            {
                self.begin_source_plan(self.source.selection.iter().cloned().collect(), None, &ctx);
            }
            if ui
                .add_enabled(
                    self.source_ready() && self.source.folder.is_some(),
                    egui::Button::new("建立子目錄…"),
                )
                .clicked()
            {
                self.source.new_folder = self.source.folder.clone();
                self.source.folder_name.clear();
            }
        });
        if let Some(issue) = self.selection_issue() {
            ui.colored_label(GOLD, issue);
        }
    }
    fn pick_move(&mut self, ctx: &egui::Context) {
        let mut picker = rfd::FileDialog::new().set_title("選擇已加入來源內的目的目錄");
        if let Some(p) = &self.source.folder {
            picker = picker.set_directory(p);
        }
        if let Some(p) = picker.pick_folder() {
            self.begin_source_plan(
                self.source.selection.iter().cloned().collect(),
                Some(p),
                ctx,
            );
        }
    }
    pub(super) fn asset_interaction(
        &mut self,
        ui: &mut egui::Ui,
        response: egui::Response,
        id: &str,
        visible: &[String],
    ) {
        let ctx = ui.ctx().clone();
        if response.double_clicked() && !self.busy && !self.source.blocked {
            self.restore_selection(id);
            self.view_request = Some(id.into());
        } else if response.clicked() {
            let (ctrl, shift) =
                ui.input(|i| (i.modifiers.command || i.modifiers.ctrl, i.modifiers.shift));
            if !ctrl && !shift {
                self.remember_selection(id);
            } else {
                self.source.before_open = None;
            }
            select_range(
                &mut self.source.selection,
                &mut self.source.anchor,
                id,
                visible,
                ctrl,
                shift,
            );
            if self.source.selection.contains(id) {
                self.select(id.into());
            } else if self.selected.as_deref() == Some(id) {
                self.selected = None;
            }
        }
        if response.drag_started() && self.source_ready() {
            if !self.source.selection.contains(id) {
                self.clear_selection();
                self.source.selection.insert(id.into());
                self.source.anchor = Some(id.into());
                self.select(id.into());
            }
            if self.selection_issue().is_none() {
                egui::DragAndDrop::set_payload(
                    &ctx,
                    DragAssets(self.source.selection.iter().cloned().collect()),
                );
            }
        }
        if response.secondary_clicked() {
            self.remember_selection(id);
            if !self.source.selection.contains(id) {
                self.source.selection.clear();
                self.source.anchor = None;
                self.source.selection.insert(id.into());
                self.select(id.into());
            }
        }
        response.context_menu(|ui| {
            if let Some(asset) = self.state.assets.iter().find(|a| a.id == id).cloned() {
                self.view_button(ui, &asset);
                if self.view_request.as_deref() == Some(id) {
                    self.restore_selection(id);
                    ui.close();
                }
                self.asset_location_button(ui, &asset);
                if self.rename_button(ui, rename::Item::Source(asset.path.clone())) {
                    ui.close();
                }
                ui.separator();
            }
            if ui
                .add_enabled(
                    self.source_ready() && self.selection_issue().is_none(),
                    egui::Button::new("移動到…"),
                )
                .clicked()
            {
                self.pick_move(&ctx);
                ui.close();
            }
            if ui
                .add_enabled(
                    self.source_ready() && self.selection_issue().is_none(),
                    egui::Button::new("移到資源回收筒…"),
                )
                .clicked()
            {
                self.begin_source_plan(self.source.selection.iter().cloned().collect(), None, &ctx);
                ui.close();
            }
        });
    }
    fn begin_source_plan(
        &mut self,
        ids: Vec<String>,
        destination: Option<PathBuf>,
        ctx: &egui::Context,
    ) {
        if !self.source_ready() {
            return;
        }
        self.source.requests = self
            .state
            .assets
            .iter()
            .filter(|a| ids.contains(&a.id))
            .cloned()
            .map(|asset| Request {
                asset,
                name: NameChoice::Skip,
            })
            .collect();
        self.source.destination = destination;
        self.source.choices.clear();
        self.replan_source(ctx);
    }
    fn replan_source(&mut self, ctx: &egui::Context) {
        for request in &mut self.source.requests {
            request.name = match self
                .source
                .choices
                .get(&source_ops::key(&request.asset.path))
            {
                Some((1, name)) => NameChoice::Rename(name.clone()),
                Some((2, _)) => NameChoice::Numbered,
                _ => NameChoice::Skip,
            };
        }
        let scope = self.source_scope();
        let requests = self.source.requests.clone();
        let destination = self.source.destination.clone();
        self.source.preview = None;
        self.source.dirty = false;
        self.job(
            ctx,
            "正在核對完整內容並建立預覽…",
            move || {
                Ok(Event::SourcePlanned(source_ops::plan(
                    &scope,
                    &requests,
                    destination.as_deref(),
                )?))
            },
        );
    }
    pub(super) fn source_finished(
        &mut self,
        record: source_ops::Record,
        state: AppState,
        ctx: &egui::Context,
    ) {
        let changes = record.changes();
        let ids = source_ops::apply_changes(&mut self.state, &changes);
        source_ops::update_queue(&mut self.queue, &changes, &state);
        self.source.selection = self
            .source
            .selection
            .iter()
            .filter_map(|id| match ids.get(id) {
                Some(v) => v.clone(),
                None => Some(id.clone()),
            })
            .collect();
        if let Some(id) = &self.selected {
            self.selected = ids.get(id).cloned().unwrap_or_else(|| Some(id.clone()));
        }
        self.state = state;
        self.source_filter.clear();
        self.source.folder = None;
        self.search.clear();
        self.quality = 0;
        self.plan = None;
        self.editor = None;
        self.source.preview = None;
        self.source.working = false;
        self.source.tree.clear();
        self.status = record.message.clone();
        self.refresh_source_history();
        if record.pending() {
            self.page = 4;
            self.messages.push(record.message);
        } else {
            self.rescan(ctx);
        }
    }
    pub(super) fn source_dialog_open(&self) -> bool {
        self.source.new_folder.is_some()
            || self.source.preview.is_some()
            || self.source.confirm_undo
    }

    pub(super) fn remap_selection(&mut self, plan: &rename::Plan) {
        let ids = source_ops::apply_changes(&mut self.state, &plan.changes());
        let remap = |id: String| ids.get(&id).cloned().flatten().unwrap_or(id);
        self.source.selection = self.source.selection.drain().map(remap).collect();
        self.source.anchor = self.source.anchor.take().map(remap);
        self.selected = self.selected.take().map(remap);
        self.source.before_open = None;
        self.source.tree.clear();
        self.source.tree_loading.clear();
        if let Some(folder) = &self.source.folder
            && let Some(new) = source_ops::relocated(folder, &plan.from, &plan.to)
        {
            self.source.folder = Some(new);
        }
        self.source.expanded = self
            .source
            .expanded
            .drain()
            .map(|k| {
                source_ops::relocated(Path::new(&k), &plan.from, &plan.to)
                    .map_or(k, |p| source_ops::key(&p))
            })
            .collect();
    }
    pub(super) fn source_dialogs(&mut self, ctx: &egui::Context) {
        if let Some(parent) = self.source.new_folder.clone() {
            egui::Modal::new(egui::Id::new("new-source-folder")).show(ctx, |ui| {
                ui.heading("建立子目錄");
                ui.label(parent.display().to_string());
                ui.text_edit_singleline(&mut self.source.folder_name);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(self.source_ready(), egui::Button::new("建立"))
                        .clicked()
                    {
                        let scope = self.source_scope();
                        let name = self.source.folder_name.clone();
                        self.source.new_folder = None;
                        self.job(ctx, "正在建立目錄…", move || {
                            Ok(Event::DirectoryCreated(
                                scope.create_directory(&parent, &name)?,
                            ))
                        });
                    }
                    if ui.button("取消").clicked() {
                        self.source.new_folder = None;
                    }
                });
            });
        }
        if let Some(plan) = self.source.preview.take() {
            let mut keep_preview = true;
            egui::Modal::new(egui::Id::new("source-preview")).show(ctx,|ui|{
                ui.set_width(720.0);ui.heading(if plan.operation==Operation::Move{"確認搬移來源內容"}else{"確認移到資源回收筒"});
                ui.label("整個肖像資料夾的子版本、原圖與附帶檔案都會一起處理。已部署的遊戲圖片不會變更。");
                if plan.operation==Operation::Recycle{ui.colored_label(GOLD,"可從 Windows 資源回收筒還原後重新掃描；不提供永久刪除。");}
                egui::ScrollArea::vertical().id_salt("source-preview-items").max_height(400.0).show(ui,|ui|{
                    for item in &plan.items {
                        ui.group(|ui|{
                            ui.label(format!("來源：{}",item.from.display()));
                            ui.label(format!("目的：{}",item.to.as_ref().map(|p|p.display().to_string()).unwrap_or_else(||"Windows 資源回收筒".into())));
                            ui.label(format!("{} 個檔案 · {:.2} MiB · 包含 {} 個已選資源",item.contents.files(),item.contents.bytes() as f64/1048576.0,item.included.len()));
                            if item.skip {ui.colored_label(GOLD,"同名衝突：目前將略過");}
                            if plan.operation==Operation::Move {
                                let choice=self.source.choices.entry(source_ops::key(&item.from)).or_insert_with(||(0,item.from.file_name().unwrap_or_default().to_string_lossy().to_string()));
                                ui.horizontal(|ui|{
                                    for (i,label) in ["原名／衝突略過","自訂名稱","自動加編號"].iter().enumerate(){if ui.selectable_value(&mut choice.0,i as u8,*label).changed(){self.source.dirty=true;}}
                                });
                                if choice.0==1 && ui.text_edit_singleline(&mut choice.1).changed(){self.source.dirty=true;}
                            }
                            ui.collapsing(format!("內容清單 · {}",item.from.file_name().unwrap_or_default().to_string_lossy()),|ui|{
                                for e in &item.contents.0 {ui.label(format!("{} {}",if e.directory{"目錄"}else{"檔案"},e.relative.display()));}
                                if item.included.len()>1 {ui.label(format!("已合併選取：{}",item.included.join("、")));}
                            });
                        });
                    }
                });
                if self.source.dirty{ui.colored_label(GOLD,"名稱選項已變更，請重新預覽。");}
                ui.horizontal(|ui|{
                    if ui.add_enabled(!self.busy,egui::Button::new("重新預覽")).clicked(){keep_preview=false;self.replan_source(ctx);}
                    if ui.add_enabled(self.source_ready()&&!self.source.dirty&&plan.items.iter().any(|i|!i.skip),egui::Button::new("確認執行")).clicked(){
                        keep_preview=false;self.source.working=true;self.cancel.store(false,Ordering::Relaxed);
                        let plan=plan.clone();
                        let mut state=self.state.clone();let cancel=self.cancel.clone();let tx=self.tx.clone();
                        self.job(ctx,"正在處理來源內容…",move||{let record=source_ops::execute(&plan,&mut state,&cancel,|s|{let _=tx.send(Event::Progress(s.into()));})?;Ok(Event::SourceFinished(Box::new(record),Box::new(state)))});
                    }
                    if ui.add_enabled(!self.busy,egui::Button::new("取消")).clicked(){keep_preview=false;}
                });
            });
            if keep_preview {
                self.source.preview = Some(plan);
            }
        }
        if self.source.confirm_undo {
            egui::Modal::new(egui::Id::new("source-undo")).show(ctx, |ui| {
                ui.heading("復原最近一批來源搬移");
                ui.label("檔案會移回原位置。原位置被占用或內容已修改時停止，不覆寫現有資料。");
                if ui
                    .add_enabled(self.source_ready(), egui::Button::new("確認復原"))
                    .clicked()
                {
                    self.source.confirm_undo = false;
                    self.run_source_history(None, false, ctx);
                }
                if ui.button("取消").clicked() {
                    self.source.confirm_undo = false;
                }
            });
        }
    }
    fn run_source_history(&mut self, id: Option<String>, finish: bool, ctx: &egui::Context) {
        if self.busy {
            return;
        }
        self.source.working = true;
        self.cancel.store(false, Ordering::Relaxed);
        let dir = self.dir.clone();
        let mut state = self.state.clone();
        let cancel = self.cancel.clone();
        let tx = self.tx.clone();
        self.job(ctx, "正在恢復來源操作…", move || {
            let progress = |s: &str| {
                let _ = tx.send(Event::Progress(s.into()));
            };
            let record = match id {
                Some(id) if finish => source_ops::finish_pending(&dir, &id, &mut state)?,
                Some(id) => source_ops::recover(&dir, &id, &mut state, &cancel, progress)?,
                None => source_ops::undo_latest(&dir, &mut state, &cancel, progress)?,
            };
            Ok(Event::SourceFinished(Box::new(record), Box::new(state)))
        });
    }
    pub(super) fn source_history_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("來源操作紀錄");
        ui.label("來源搬移與遊戲部署分開復原。刪除請使用 Windows 資源回收筒還原。");
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!self.busy, egui::Button::new("重新讀取紀錄"))
                .clicked()
            {
                self.refresh_source_history();
            }
            if ui
                .add_enabled(
                    self.source_ready() && self.source.history.iter().any(|r| r.can_undo()),
                    egui::Button::new("復原最近搬移…"),
                )
                .clicked()
            {
                self.source.confirm_undo = true;
            }
        });
        let mut action = None;
        egui::ScrollArea::vertical().show(ui,|ui|{
            for r in &self.source.history {
                ui.group(|ui|{
                    ui.label(RichText::new(format!("{} · {} · {} 項完成",if r.operation==Operation::Move{"搬移"}else{"回收筒"},if r.undoing{"復原"}else{"執行"},r.completed())).color(GOLD));
                    ui.label(&r.message);ui.small(&r.id);
                    if r.pending() || !r.synced {
                        if ui.add_enabled(!self.busy,egui::Button::new("恢復／重試此操作")).clicked(){action=Some((r.id.clone(),false));}
                        if ui.add_enabled(!self.busy&&!r.undoing,egui::Button::new("結束未開始項目／回收結果不明項目")).on_hover_text("已開始的搬移不能捨棄；完成項目保留。回收結果不明時請先檢查 Windows 資源回收筒。").clicked(){action=Some((r.id.clone(),true));}
                    }
                    ui.collapsing("逐項結果",|ui|{for i in &r.items{
                        let t=if r.undoing{i.undo.as_ref().unwrap_or(&i.forward)}else{&i.forward};
                        ui.label(format!("{} → {} · {} · {}",t.from.display(),t.to.as_ref().map(|p|p.display().to_string()).unwrap_or_else(||"回收筒".into()),t.phase.label(),i.message));
                    }});
                });
            }
        });
        if let Some((id, finish)) = action {
            self.run_source_history(Some(id), finish, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multi_selection_supports_ctrl_shift_and_stable_anchor() {
        let visible = vec!["a".into(), "b".into(), "c".into(), "d".into()];
        let mut s = HashSet::new();
        let mut a = None;
        select_range(&mut s, &mut a, "b", &visible, false, false);
        assert_eq!(s.len(), 1);
        select_range(&mut s, &mut a, "d", &visible, false, true);
        assert_eq!(s.len(), 3);
        assert!(!s.contains("a"));
        select_range(&mut s, &mut a, "c", &visible, true, false);
        assert_eq!(s.len(), 2);
        assert!(!s.contains("c"));
        select_range(&mut s, &mut a, "a", &visible, true, true);
        assert_eq!(s.len(), 4);
    }
}
