use super::*;
use rename::{Item, Plan};

#[derive(Default)]
pub(super) struct RenameUi {
    dialog: Option<Dialog>,
    pub blocked: Option<String>,
}
struct Dialog {
    item: Item,
    name: String,
    focus: bool,
    destination: Result<PathBuf, String>,
    preview: Option<Box<Plan>>,
    error: Option<String>,
}
impl RenameUi {
    pub fn set_preview(&mut self, plan: Box<Plan>) {
        if let Some(dialog) = self.dialog.as_mut() {
            dialog.preview = Some(plan);
        }
    }
    pub fn handle_error(&mut self, dir: &Path, message: &str) -> bool {
        if rename::ensure_ready(dir).is_err() || self.blocked.is_some() {
            self.blocked = Some(message.into());
            self.dialog = None;
            return true;
        }
        if let Some(dialog) = self.dialog.as_mut() {
            dialog.preview = None;
            dialog.error = Some(message.into());
            return true;
        }
        false
    }
}

impl PortraitApp {
    fn begin_rename(&mut self, item: Item) {
        if !self.source_ready() || self.source_dialog_open() || self.rename_ui.dialog.is_some() {
            return;
        }
        match item.check(&self.dir, &self.state) {
            Ok(_) => {
                self.rename_ui.dialog = Some(Dialog {
                    name: item.current_name(),
                    item,
                    focus: true,
                    preview: None,
                    error: None,
                    destination: Err("請輸入新名稱".into()),
                })
            }
            Err(e) => self.messages.push(format!("無法更名：{e:#}")),
        }
    }
    pub(super) fn rename_button(&mut self, ui: &mut egui::Ui, item: Item) -> bool {
        if ui
            .add_enabled(self.source_ready(), egui::Button::new("重新命名…"))
            .on_hover_text("F2 · 僅更名此項目")
            .clicked()
        {
            self.begin_rename(item);
            return true;
        }
        false
    }
    pub(super) fn rename_shortcut(&mut self, ctx: &egui::Context) {
        if self.busy
            || self.rename_ui.dialog.is_some()
            || self.show_paths
            || !self.messages.is_empty()
            || ctx.wants_keyboard_input()
            || !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F2))
        {
            return;
        }
        if self.page == 0 {
            let path = match self.source.selection.len() {
                0 => self.source.folder.clone(),
                1 => self
                    .state
                    .assets
                    .iter()
                    .find(|a| self.source.selection.contains(&a.id))
                    .map(|a| a.path.clone()),
                _ => None,
            };
            if let Some(p) = path {
                self.begin_rename(Item::Source(p));
            } else {
                self.status = "請先選取一個目錄或素材再按 F2".into();
            }
        } else if self.page == 5
            && let Some(e) = self.game_ui.selection()
        {
            self.begin_rename(Item::Game(e.asset.suggested.clone()));
        }
    }

    pub(super) fn retry_rename_panel(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("更名同步尚未完成");
            ui.label("請先核對下列訊息，完成同步後才能繼續操作。重試不會再次更名。");
            ui.colored_label(GOLD, self.rename_ui.blocked.as_deref().unwrap_or_default());
            if ui
                .add_enabled(!self.busy, egui::Button::new("重試同步"))
                .clicked()
            {
                let app = self.dir.clone();
                let mut state = self.state.clone();
                self.job(ctx, "正在同步更名…", move || {
                    let plan = rename::recover(&app, &mut state)?;
                    Ok(Event::Renamed(plan.map(Box::new), Box::new(state)))
                });
            }
        });
    }

    pub(super) fn finish_rename(
        &mut self,
        ctx: &egui::Context,
        plan: Option<Box<Plan>>,
        state: AppState,
    ) {
        let retry = self.rename_ui.blocked.is_some();
        let using_suggestion = plan
            .as_ref()
            .is_some_and(|p| matches!(p.item, Item::Source(_)))
            && self.selected.as_ref().is_some_and(|id| {
                self.state
                    .assets
                    .iter()
                    .any(|a| &a.id == id && a.suggested == self.target)
                    && !self.state.mappings.iter().any(|m| &m.asset_id == id)
            });
        self.rename_ui = Default::default();
        self.plan = None;
        if let Some(p) = plan {
            p.sync_queue(&state, &mut self.queue);
            if matches!(p.item, Item::Source(_)) {
                self.remap_selection(&p);
                if let Some(editor) = &mut self.editor
                    && let Some(new) =
                        source_ops::relocated(&editor.recipe.original, &p.from, &p.to)
                {
                    editor.recipe.original = new;
                }
            } else if let Item::Game(old) = &p.item {
                if old.kind == self.target.kind
                    && old.name.to_lowercase() == self.target.name.to_lowercase()
                {
                    self.target.name.clone_from(&p.name);
                }
                let target = TargetSpec {
                    kind: old.kind,
                    name: p.name.clone(),
                };
                self.game_ui.selected = deploy::target_path(&state.game_data, &target)
                    .ok()
                    .map(|path| storage::path_key(&path));
                self.game_ui.loaded = false;
            }
            self.status = format!("已更名為 {}", p.to.display());
        } else {
            self.status = "已核對更名狀態，原位置未變更".into();
        }
        self.state = state;
        if using_suggestion && let Some(id) = self.selected.clone() {
            self.select(id);
        } else {
            self.refresh_targets();
        }
        if retry {
            self.refresh_source_history();
            self.rescan(ctx);
        }
    }
    pub(super) fn rename_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.rename_ui.dialog.take() else {
            return;
        };
        let mut close = false;
        egui::Modal::new(egui::Id::new("rename-dialog")).show(ctx, |ui| {
            ui.set_width(550.);
            let game = matches!(d.item, Item::Game(_));
            ui.heading(if game {
                "重新命名遊戲肖像"
            } else {
                "重新命名來源項目"
            });
            ui.label(if game {
                "將同步下列配對與待部署目標，保留來源名稱。請確認新名稱符合遊戲使用的角色名稱。"
            } else {
                "資料夾內所有子項目的路徑會一併更新。遊戲目標與圖片保持原樣。"
            });
            if let Ok(path) = d.item.path(&self.state) {
                ui.label(format!("原位置　{}", path.display()));
            }
            ui.add_enabled_ui(!self.busy, |ui| {
                ui.label("新名稱");
                let mut input = egui::TextEdit::singleline(&mut d.name)
                    .desired_width(f32::INFINITY)
                    .show(ui);
                if d.focus {
                    use egui::text::{CCursor, CCursorRange};
                    input.response.request_focus();
                    input.state.cursor.set_char_range(Some(CCursorRange::two(
                        CCursor::new(0),
                        CCursor::new(d.name.chars().count()),
                    )));
                    input.state.store(ui.ctx(), input.response.id);
                    d.focus = false;
                }
                if input.response.changed() {
                    d.preview = None;
                    d.error = None;
                    d.destination = d
                        .item
                        .destination(&self.dir, &self.state, &d.name)
                        .map_err(|e| format!("{e:#}"));
                }
                match &d.destination {
                    Ok(to) => {
                        ui.label(format!("新位置　{}", to.display()));
                    }
                    Err(e) => {
                        ui.colored_label(GOLD, e);
                    }
                }
                if let Some(e) = &d.error {
                    ui.colored_label(GOLD, e);
                }
                if let Some(p) = &d.preview {
                    ui.separator();
                    ui.label(format!(
                        "{} 個檔案   ·   {} 筆配對   ·   {} 個待部署項目",
                        p.contents.files(),
                        p.mappings.len(),
                        p.queued.len()
                    ));
                    egui::ScrollArea::vertical()
                        .max_height(175.)
                        .show(ui, |ui| {
                            for id in &p.mappings {
                                if let Some(m) =
                                    self.state.mappings.iter().find(|m| &m.asset_id == id)
                                {
                                    let label = self
                                        .state
                                        .assets
                                        .iter()
                                        .find(|a| &a.id == id)
                                        .map_or(id, |a| &a.label);
                                    ui.label(format!("配對　{} → {}", label, m.target.name));
                                }
                            }
                            for &i in &p.queued {
                                if let Some(r) = self.queue.get(i) {
                                    ui.label(format!(
                                        "待部署 #{}　{} → {}",
                                        i + 1,
                                        r.asset.label,
                                        r.target.name
                                    ));
                                }
                            }
                            for batch in &p.batches {
                                ui.colored_label(
                                    GOLD,
                                    format!("還原批次 {batch} 前需先改回原名。"),
                                );
                            }
                        });
                    ui.label("更名不提供復原。需要時可再次更名。");
                }
                ui.horizontal(|ui| {
                    let label = if d.preview.is_some() {
                        "確認更名"
                    } else {
                        "預覽影響"
                    };
                    if ui
                        .add_enabled(d.destination.is_ok(), egui::Button::new(label))
                        .clicked()
                    {
                        d.error = None;
                        let app = self.dir.clone();
                        let mut state = self.state.clone();
                        let queue = self.queue.clone();
                        if let Some(plan) = d.preview.take() {
                            self.job(ctx, "正在更名及同步配對…", move || {
                                rename::execute(&app, &mut state, &queue, &plan)?;
                                Ok(Event::Renamed(Some(plan), Box::new(state)))
                            });
                        } else {
                            let (item, name) = (d.item.clone(), d.name.clone());
                            self.job(ctx, "正在檢查更名影響…", move || {
                                Ok(Event::RenamePreview(Box::new(rename::preview(
                                    &app, &state, &queue, item, &name,
                                )?)))
                            });
                        }
                    }
                    if !self.busy
                        && (ui.button("取消").clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Escape)))
                    {
                        close = true
                    }
                });
            });
            if self.busy {
                ui.spinner();
                ui.label(&self.status);
            }
        });
        if !close {
            self.rename_ui.dialog = Some(d);
        } else {
            self.status = "已取消更名，沒有修改檔案".into();
        }
    }
}
