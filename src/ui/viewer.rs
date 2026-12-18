use super::*;
mod loader;
pub(super) use loader::Loader;
use loader::Picture;

#[derive(Default)]
struct Camera {
    zoom: Option<f32>,
    pan: Vec2,
}

impl Camera {
    fn fit(view: Vec2, pixels: Vec2, dpi: f32) -> f32 {
        (view.x * dpi / pixels.x)
            .min(view.y * dpi / pixels.y)
            .clamp(f32::EPSILON, 1.0)
    }

    fn adjust(&mut self, fit: f32, factor: f32, anchor: Vec2) {
        let before = self.zoom.unwrap_or(fit);
        let after = (before * factor).clamp(fit.min(0.05), 8.);
        self.pan = anchor + (self.pan - anchor) * (after / before);
        self.zoom = Some(after);
    }

    fn position(&mut self, view: egui::Rect, extent: Vec2, dpi: f32) -> egui::Pos2 {
        // Keep an edge reachable when panning or resizing the window.
        let limit = (view.size() + extent) * 0.5 - extent.min(Vec2::splat(80.)) * 0.5;
        self.pan = self.pan.clamp(-limit, limit);
        let origin = view.center() + self.pan - extent * 0.5;
        egui::pos2(
            (origin.x * dpi).round() / dpi,
            (origin.y * dpi).round() / dpi,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Group,
    Detail(Slot),
    Original,
}

struct Panel {
    slot: Option<Slot>,
    optional: bool,
    picture: Option<Picture>,
}

impl Panel {
    fn size(&self) -> Vec2 {
        let (w, h) = self.slot.map_or((640, 480), Slot::size);
        self.picture
            .as_ref()
            .map(|p| p.size)
            .filter(|s| s.x > 0. && s.y > 0.)
            .unwrap_or_else(|| egui::vec2(w as f32, h as f32))
    }
    fn caption(&self) -> String {
        let Some(pic) = &self.picture else {
            return format!(
                "{} · {}",
                self.slot.map_or("原圖", Slot::name),
                if self.optional { "選用" } else { "缺少" }
            );
        };
        let name = pic.path.file_name().unwrap_or_default().to_string_lossy();
        if pic.error.is_some() {
            return format!("{name} · 讀取失敗");
        }
        if pic.size.x == 0. {
            return format!("{name} · 載入中…");
        }
        let mismatch = self
            .slot
            .is_some_and(|slot| slot.size() != (pic.size.x as u32, pic.size.y as u32));
        format!(
            "{name}  {} × {}{}",
            pic.size.x,
            pic.size.y,
            if mismatch { " · 非標準尺寸" } else { "" }
        )
    }
}

fn source_original(asset: &PortraitAsset) -> anyhow::Result<PathBuf> {
    if asset.is_original() {
        return Ok(asset.path.clone());
    }
    let recipe = asset.path.join("recipe.json");
    storage::ensure_safe_path(&recipe)?;
    anyhow::ensure!(recipe.is_file(), "此組沒有製作原圖設定");
    let path = imaging::load_recipe(&recipe)?.original;
    anyhow::ensure!(path.is_file(), "找不到製作原圖：{}", path.display());
    Ok(path)
}

const GAP: f32 = 32.;
fn dimensions(panels: &[Panel]) -> Vec2 {
    let mut size = Vec2::ZERO;
    for panel in panels {
        let s = panel.size();
        if size.x > 0. {
            size.x += GAP;
        }
        size.x += s.x;
        size.y = size.y.max(s.y);
    }
    size
}

pub(super) struct Viewer {
    game: bool,
    assets: Vec<PortraitAsset>,
    index: usize,
    mode: Mode,
    panels: Vec<Panel>,
    original: Result<PathBuf, String>,
    camera: Camera,
    pub notice: String,
}

impl Viewer {
    pub fn new(
        ctx: &egui::Context,
        loader: &Loader,
        assets: Vec<PortraitAsset>,
        index: usize,
    ) -> Self {
        Self::open(ctx, loader, assets, index, false)
    }

    pub(super) fn open(
        ctx: &egui::Context,
        loader: &Loader,
        assets: Vec<PortraitAsset>,
        index: usize,
        game: bool,
    ) -> Self {
        let mut view = Self {
            game,
            assets,
            index,
            mode: Mode::Original,
            panels: vec![],
            original: Err(String::new()),
            camera: Camera::default(),
            notice: String::new(),
        };
        view.page(ctx, loader, index);
        view
    }

    fn page(&mut self, ctx: &egui::Context, loader: &Loader, index: usize) {
        if index >= self.assets.len() {
            return;
        }
        self.index = index;
        let asset = &self.assets[index];
        self.original = if self.game {
            Err("遊戲資源只檢視規格圖".into())
        } else {
            source_original(asset).map_err(|e| format!("{e:#}"))
        };
        self.change(
            ctx,
            loader,
            if asset.is_original() {
                Mode::Original
            } else {
                Mode::Group
            },
        );
    }

    fn change(&mut self, ctx: &egui::Context, loader: &Loader, mode: Mode) {
        self.mode = mode;
        self.camera = Camera::default();
        self.notice.clear();
        self.panels.clear();
        let asset = &self.assets[self.index];
        let load = |info: &ImageInfo| {
            loader.load(
                ctx,
                info.path.clone(),
                egui::vec2(info.width as f32, info.height as f32),
            )
        };
        if mode == Mode::Original {
            let picture = asset.original.as_ref().map(load).or_else(|| {
                self.original
                    .as_ref()
                    .ok()
                    .map(|path| loader.load(ctx, path.clone(), Vec2::ZERO))
            });
            self.panels.push(Panel {
                slot: None,
                optional: false,
                picture,
            });
        } else {
            for slot in Slot::ALL {
                if mode == Mode::Group || mode == Mode::Detail(slot) {
                    self.panels.push(Panel {
                        slot: Some(slot),
                        optional: self.game
                            && asset.suggested.kind == TargetKind::Npc
                            && slot != Slot::Medium,
                        picture: asset.slots[slot.index()].as_ref().map(load),
                    });
                }
            }
        }
        ctx.request_repaint();
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        loader: &Loader,
        busy: bool,
    ) -> (bool, Option<Location>) {
        for panel in &mut self.panels {
            if let Some(pic) = &mut panel.picture {
                pic.poll(ctx);
            }
        }
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut open = None;
        let mut previous = ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft));
        let mut next = ctx.input(|i| i.key_pressed(egui::Key::ArrowRight));
        let mut switch = None;
        let asset = &self.assets[self.index];
        egui::TopBottomPanel::top("viewer-header").show(ctx, |ui| {
            ui.add_space(5.);
            ui.horizontal(|ui| {
                previous |= ui
                    .add_enabled(self.index > 0, egui::Button::new("← 上一項"))
                    .clicked();
                ui.label(format!("{} / {}", self.index + 1, self.assets.len()));
                next |= ui
                    .add_enabled(
                        self.index + 1 < self.assets.len(),
                        egui::Button::new("下一項 →"),
                    )
                    .clicked();
                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close |= ui.button("關閉 ×").on_hover_text("Esc").clicked();
                    ui.add(
                        egui::Label::new(RichText::new(&asset.label).strong().color(GOLD))
                            .truncate(),
                    )
                    .on_hover_text(asset.path.display().to_string());
                });
            });
            ui.add_space(5.);
        });
        let mut fit_now = ctx.input(|i| i.key_pressed(egui::Key::Num0));
        let mut actual = ctx.input(|i| i.key_pressed(egui::Key::Num1));
        let mut factor = 1.;
        egui::TopBottomPanel::bottom("viewer-tools").show(ctx, |ui| {
            ui.add_space(5.);
            ui.columns(self.panels.len(), |columns| {
                for (col, panel) in columns.iter_mut().zip(&self.panels) {
                    let caption = panel.caption();
                    let tooltip = panel
                        .picture
                        .as_ref()
                        .and_then(|p| p.error.as_deref())
                        .unwrap_or(&caption);
                    col.vertical_centered(|ui| {
                        ui.add(egui::Label::new(RichText::new(&caption).color(GOLD)).truncate())
                            .on_hover_text(tooltip);
                    });
                }
            });
            ui.separator();
            if !self.notice.is_empty() {
                ui.add(egui::Label::new(&self.notice).wrap());
            }
            ui.horizontal_wrapped(|ui| {
                fit_now |= ui.button("符合視窗").on_hover_text("0").clicked();
                actual |= ui.button("100%").on_hover_text("1").clicked();
                if ui.button("−").clicked() {
                    factor = 1. / 1.2;
                }
                if ui.button("＋").clicked() {
                    factor = 1.2;
                }
                ui.separator();
                if !asset.is_original() {
                    if self.mode != Mode::Group && ui.button("返回並排").clicked() {
                        switch = Some(Mode::Group);
                    }
                    if !self.game
                        && self.mode != Mode::Original
                        && ui
                            .add_enabled(self.original.is_ok(), egui::Button::new("查看製作原圖"))
                            .on_disabled_hover_text(
                                self.original.as_ref().err().cloned().unwrap_or_default(),
                            )
                            .clicked()
                    {
                        switch = Some(Mode::Original);
                    }
                }
                if self.mode == Mode::Original {
                    if let Ok(path) = &self.original
                        && ui
                            .add_enabled(!busy, egui::Button::new("在檔案總管中顯示"))
                            .clicked()
                    {
                        open = Some(Location::File(path.clone()));
                    }
                } else if ui
                    .add_enabled(!busy, egui::Button::new("開啟資源目錄"))
                    .clicked()
                {
                    open = Some(Location::Folder(asset.path.clone()));
                }
            });
            ui.add_space(5.);
        });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(14, 17, 22))
                    .inner_margin(12.),
            )
            .show(ctx, |ui| {
                let (rect, response) =
                    ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
                let dpi = ctx.pixels_per_point();
                let size = dimensions(&self.panels);
                let fit = Camera::fit(rect.size(), size, dpi);
                if fit_now {
                    self.camera = Camera::default();
                }
                if actual {
                    self.camera = Camera {
                        zoom: Some(1.),
                        pan: Vec2::ZERO,
                    };
                }
                if factor != 1. {
                    self.camera.adjust(fit, factor, Vec2::ZERO);
                }
                if let Some(pos) = response.hover_pos() {
                    let wheel = wheel::steps(ui);
                    if wheel != 0. {
                        self.camera.adjust(
                            fit,
                            1.15_f32.powf(wheel.clamp(-60., 60.)),
                            pos - rect.center(),
                        );
                    }
                }
                if response.dragged_by(egui::PointerButton::Primary) {
                    self.camera.pan += response.drag_delta();
                }
                let zoom = self.camera.zoom.unwrap_or(fit);
                let scale = zoom / dpi;
                let extent = size * scale;
                let origin = self.camera.position(rect, extent, dpi);
                let painter = ui.painter_at(rect);
                let mut x = origin.x;
                for panel in &self.panels {
                    let shown = panel.size() * scale;
                    let top = origin.y + (extent.y - shown.y) * 0.5;
                    let corner = egui::pos2((x * dpi).round() / dpi, (top * dpi).round() / dpi);
                    let area = egui::Rect::from_min_size(corner, shown);
                    painter.rect_filled(area, 0., Color32::from_rgb(32, 37, 44));
                    if let Some(pic) = &panel.picture {
                        pic.paint(&painter, area, scale);
                        if self.mode == Mode::Group
                            && pic.error.is_none()
                            && response
                                .interact_pointer_pos()
                                .is_some_and(|p| area.contains(p))
                            && response.clicked()
                        {
                            switch = panel.slot.map(Mode::Detail);
                        }
                    } else {
                        painter.with_clip_rect(area.intersect(rect)).text(
                            area.center(),
                            egui::Align2::CENTER_CENTER,
                            if panel.optional {
                                "選用尺寸"
                            } else {
                                "缺少圖片"
                            },
                            egui::FontId::proportional(14.),
                            MUTED,
                        );
                    }
                    x += shown.x + GAP * scale;
                }
                let label = format!("{:.1}%", zoom * 100.);
                let text = painter.layout_no_wrap(label, egui::FontId::proportional(14.), GOLD);
                let badge =
                    egui::Rect::from_min_size(rect.left_top(), text.size() + egui::vec2(16., 8.));
                painter.rect_filled(badge, 4., Color32::from_black_alpha(200));
                painter.galley(badge.min + egui::vec2(8., 4.), text, GOLD);
            });
        if previous && self.index > 0 {
            self.page(ctx, loader, self.index - 1);
        } else if next && self.index + 1 < self.assets.len() {
            self.page(ctx, loader, self.index + 1);
        } else if let Some(mode) = switch {
            self.change(ctx, loader, mode);
        }
        (close, open)
    }
}

#[cfg(test)]
mod interaction;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fit_and_zoom_keep_physical_pixels_and_pointer_anchor() {
        let screen = egui::vec2(800., 600.);
        let pixels = egui::vec2(2400., 1200.);
        for dpi in [1., 1.25, 1.5, 2.] {
            let fit = Camera::fit(screen, pixels, dpi);
            assert!((pixels.x * fit / dpi - 800.).abs() < 0.001);
            assert_eq!(Camera::fit(screen, Vec2::splat(32.), dpi), 1.);
            let mut cam = Camera {
                zoom: Some(1.),
                pan: egui::vec2(20., 0.),
            };
            let anchor = egui::vec2(55., 60.);
            let pixel = (anchor - cam.pan) * dpi;
            cam.adjust(fit, 2., anchor);
            assert_eq!((anchor - cam.pan) * dpi / cam.zoom.unwrap(), pixel);
            cam.adjust(fit, 100., anchor);
            assert_eq!(cam.zoom, Some(8.));
            cam.adjust(0.02, 0.0001, anchor);
            assert_eq!(cam.zoom, Some(0.02));
        }
    }
}
