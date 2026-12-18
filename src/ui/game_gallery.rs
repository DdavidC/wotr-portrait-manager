use super::*;
use game::{Entry, Quality};

#[derive(Default)]
pub(super) struct GameUi {
    pub gallery: game::Gallery,
    pub loaded: bool,
    pub selected: Option<String>,
    kind: Option<TargetKind>,
    quality: Option<Quality>,
    search: String,
}
fn category(k: TargetKind) -> &'static str {
    match k {
        TargetKind::General => "一般肖像",
        TargetKind::Character => "角色肖像",
        TargetKind::Npc => "NPC 肖像",
    }
}
fn color(q: Quality) -> Color32 {
    match q {
        Quality::Complete => Color32::from_rgb(132, 202, 167),
        Quality::Partial => GOLD,
        Quality::Empty => MUTED,
        Quality::Error => Color32::LIGHT_RED,
    }
}
impl GameUi {
    fn visible(&self) -> Vec<usize> {
        self.gallery
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.matches(self.kind, self.quality, self.search.trim()))
            .map(|(i, _)| i)
            .collect()
    }
    pub(super) fn selection(&self) -> Option<&Entry> {
        self.gallery
            .entries
            .iter()
            .find(|e| self.selected.as_ref() == Some(&e.asset.id))
    }
}
impl PortraitApp {
    fn scan_game(&mut self, ctx: &egui::Context) {
        let root = self.state.game_data.clone();
        let cache = self.dir.join("thumbnails");
        self.game_ui.loaded = true;
        self.job(ctx, "正在讀取遊戲肖像…", move || {
            Ok(Event::GameScanned(game::scan(&root, &cache)))
        });
    }
    fn game_actions(
        &mut self,
        ui: &mut egui::Ui,
        entry: &Entry,
        view: &mut Option<String>,
    ) -> bool {
        let a = &entry.asset;
        if ui
            .add_enabled(
                !self.busy && entry.viewable(),
                egui::Button::new("查看圖片"),
            )
            .on_disabled_hover_text("沒有可讀取的肖像圖片")
            .clicked()
        {
            *view = Some(a.id.clone());
            return true;
        }
        if ui
            .add_enabled(!self.busy, egui::Button::new("開啟目錄"))
            .on_hover_text(a.path.display().to_string())
            .clicked()
        {
            self.open_location(ui.ctx(), Location::Folder(a.path.clone()));
            return true;
        }
        self.rename_button(ui, rename::Item::Game(a.suggested.clone()))
    }
    fn game_details(&mut self, ui: &mut egui::Ui, view: &mut Option<String>) {
        ui.heading("遊戲肖像詳情");
        let Some(entry) = self.game_ui.selection().cloned() else {
            ui.label("選擇肖像目錄，查看各尺寸與檔案位置。");
            return;
        };
        let a = &entry.asset;
        ui.add_space(8.);
        ui.label(RichText::new(&a.label).strong().color(GOLD).size(19.));
        ui.colored_label(
            color(entry.quality),
            format!(
                "{}  ·  {}",
                category(a.suggested.kind),
                entry.quality.label()
            ),
        );
        ui.label(
            RichText::new(a.path.display().to_string())
                .small()
                .color(MUTED),
        );
        ui.separator();
        for slot in Slot::ALL {
            let info = match &a.slots[slot.index()] {
                Some(i) if i.error.is_some() => "讀取失敗".to_owned(),
                Some(i) => format!("{} × {}", i.width, i.height),
                None if a.suggested.kind == TargetKind::Npc && slot != Slot::Medium => {
                    "選用".to_owned()
                }
                None => "缺少".to_owned(),
            };
            ui.label(format!("{}   {}", slot.name(), info));
        }
        for e in &entry.errors {
            ui.colored_label(Color32::LIGHT_RED, e);
        }
        if entry.variant {
            ui.colored_label(
                GOLD,
                "偵測到子版本標記。此處僅顯示根目錄的圖片，遊戲可能使用其他版本。",
            );
        }
        ui.separator();
        self.game_actions(ui, &entry, view);
    }

    fn game_card(&mut self, ui: &mut egui::Ui, entry: &Entry, view: &mut Option<String>) {
        let a = &entry.asset;
        let selected = self.game_ui.selected.as_ref() == Some(&a.id);
        let frame = egui::Frame::new()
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
            .inner_margin(8);
        let tile = frame.show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(144.);
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(144., 176.), egui::Sense::hover());
                if let Some(path) = &a.thumbnail
                    && let Some(tex) = self.texture(path)
                {
                    let size = tex.size_vec2();
                    let scale = (rect.width() / size.x).min(rect.height() / size.y);
                    ui.painter().image(
                        tex.id(),
                        egui::Rect::from_center_size(rect.center(), size * scale),
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                        Color32::WHITE,
                    );
                } else {
                    ui.painter()
                        .rect_filled(rect, 5., Color32::from_rgb(23, 27, 33));
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        if entry.quality == Quality::Empty {
                            "無圖片"
                        } else if a.thumbnail.is_some() {
                            "載入中…"
                        } else {
                            "無預覽"
                        },
                        egui::FontId::proportional(15.),
                        MUTED,
                    );
                }
                ui.add(
                    egui::Label::new(RichText::new(&a.label).strong().color(if selected {
                        GOLD
                    } else {
                        Color32::WHITE
                    }))
                    .truncate(),
                );
                ui.label(
                    RichText::new(format!(
                        "{}  ·  {}",
                        category(a.suggested.kind),
                        entry.quality.label()
                    ))
                    .small()
                    .color(color(entry.quality)),
                );
            });
        });
        let response = tile
            .response
            .interact(egui::Sense::click())
            .on_hover_text(a.path.display().to_string());
        if response.clicked() || response.secondary_clicked() {
            self.game_ui.selected = Some(a.id.clone());
        }
        if response.double_clicked() && entry.viewable() && !self.busy {
            *view = Some(a.id.clone());
        }
        response.context_menu(|ui| {
            if self.game_actions(ui, entry, view) {
                ui.close();
            }
        });
    }

    pub(super) fn game_gallery(&mut self, ctx: &egui::Context) {
        if !self.game_ui.loaded && !self.busy && !self.source.blocked {
            self.scan_game(ctx);
        }
        let mut view = None;
        egui::SidePanel::left("game-kinds")
            .default_width(195.)
            .min_width(165.)
            .show(ctx, |ui| {
                ui.heading("遊戲肖像");
                ui.label(RichText::new("遊戲使用者資料").small().color(MUTED))
                    .on_hover_text(self.state.game_data.display().to_string());
                ui.separator();
                for kind in [
                    None,
                    Some(TargetKind::General),
                    Some(TargetKind::Character),
                    Some(TargetKind::Npc),
                ] {
                    let count = self
                        .game_ui
                        .gallery
                        .entries
                        .iter()
                        .filter(|e| kind.is_none_or(|k| k == e.asset.suggested.kind))
                        .count();
                    ui.selectable_value(
                        &mut self.game_ui.kind,
                        kind,
                        format!("{}  ({count})", kind.map_or("全部", category)),
                    );
                }
                ui.separator();
                if ui
                    .add_enabled(
                        !self.busy && !self.source.blocked,
                        egui::Button::new("重新掃描"),
                    )
                    .clicked()
                {
                    self.scan_game(ctx);
                }
                if ui
                    .add_enabled(self.source_ready(), egui::Button::new("遊戲路徑設定"))
                    .clicked()
                {
                    self.show_paths = true;
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for warning in &self.game_ui.gallery.warnings {
                        ui.colored_label(GOLD, warning);
                    }
                });
            });
        egui::SidePanel::right("game-info")
            .default_width(275.)
            .min_width(225.)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.game_details(ui, &mut view));
            });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading("遊戲資源");
                ui.add(
                    egui::TextEdit::singleline(&mut self.game_ui.search)
                        .hint_text("搜尋名稱…")
                        .desired_width(180.),
                );
                egui::ComboBox::from_id_salt("game-status")
                    .selected_text(self.game_ui.quality.map_or("全部狀態", Quality::label))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.game_ui.quality, None, "全部狀態");
                        for q in Quality::ALL {
                            ui.selectable_value(&mut self.game_ui.quality, Some(q), q.label());
                        }
                    });
            });
            let visible = self.game_ui.visible();
            if !self.busy
                && !visible.iter().any(|&i| {
                    Some(&self.game_ui.gallery.entries[i].asset.id)
                        == self.game_ui.selected.as_ref()
                })
            {
                self.game_ui.selected = None;
            }
            ui.label(
                RichText::new(format!("{} 個目錄", visible.len()))
                    .small()
                    .color(MUTED),
            );
            if visible.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(45.);
                    ui.label(if self.busy {
                        "讀取中…"
                    } else if self.source.blocked {
                        "請先處理未完成的來源操作"
                    } else {
                        "沒有符合條件的肖像目錄"
                    });
                });
                return;
            }
            let columns = ((ui.available_width() / 172.).floor() as usize).max(1);
            egui::ScrollArea::vertical().id_salt("game-grid").show_rows(
                ui,
                248.,
                visible.len().div_ceil(columns),
                |ui, rows| {
                    for row in rows {
                        ui.horizontal(|ui| {
                            for &i in visible.iter().skip(row * columns).take(columns) {
                                let e = self.game_ui.gallery.entries[i].clone();
                                ui.push_id(&e.asset.id, |ui| self.game_card(ui, &e, &mut view));
                            }
                        });
                    }
                },
            );
            if let Some(id) = view {
                let assets: Vec<_> = visible
                    .iter()
                    .map(|&i| &self.game_ui.gallery.entries[i])
                    .filter(|e| e.viewable())
                    .map(|e| e.asset.clone())
                    .collect();
                if let Some(index) = assets.iter().position(|a| a.id == id) {
                    self.viewer =
                        Some(viewer::Viewer::open(ctx, &self.loader, assets, index, true));
                    ctx.request_repaint();
                }
            }
        });
    }
}
