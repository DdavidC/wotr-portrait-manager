use super::*;
use image::GenericImageView;
use std::sync::Weak;

// Only one full decode at a time. Each request owns its own bounded reply
// channel so changing pages releases pending pixels and unblocks the worker.
pub(in crate::ui) struct Loader(mpsc::Sender<Request>);

struct Request {
    path: PathBuf,
    tile_side: u32,
    ctx: egui::Context,
    live: Weak<()>,
    reply: mpsc::SyncSender<Part>,
}

enum Part {
    Size(Vec2),
    Tile(Vec2, egui::ColorImage),
    End(Result<(), String>),
}

struct Tile {
    offset: Vec2,
    texture: TextureHandle,
}

pub(super) struct Picture {
    pub path: PathBuf,
    pub size: Vec2,
    pub error: Option<String>,
    pub loading: bool,
    tiles: Vec<Tile>,
    _live: Arc<()>,
    reply: mpsc::Receiver<Part>,
}

impl Default for Loader {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel::<Request>();
        std::thread::spawn(move || {
            while let Ok(request) = rx.recv() {
                if request.live.upgrade().is_none() {
                    continue;
                }
                let result = request.decode().map_err(|e| format!("{e:#}"));
                request.send(Part::End(result));
            }
        });
        Self(tx)
    }
}

impl Request {
    fn send(&self, part: Part) -> bool {
        if self.reply.send(part).is_err() {
            return false;
        }
        self.ctx.request_repaint();
        true
    }

    fn decode(&self) -> anyhow::Result<()> {
        storage::ensure_safe_path(&self.path)?;
        let (image, _) = imaging::decode(&self.path)?;
        let (width, height) = image.dimensions();
        if !self.send(Part::Size(egui::vec2(width as f32, height as f32))) {
            return Ok(());
        }
        let side = self.tile_side;
        for y in (0..height).step_by(side as usize) {
            for x in (0..width).step_by(side as usize) {
                if self.live.upgrade().is_none() {
                    return Ok(());
                }
                let (w, h) = ((width - x).min(side), (height - y).min(side));
                let bytes = image.crop_imm(x, y, w, h).into_rgba8();
                let pixels = egui::ColorImage::from_rgba_unmultiplied(
                    [w as usize, h as usize],
                    bytes.as_raw(),
                );
                if !self.send(Part::Tile(egui::vec2(x as f32, y as f32), pixels)) {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

impl Loader {
    pub(super) fn load(&self, ctx: &egui::Context, path: PathBuf, size: Vec2) -> Picture {
        let (reply, rx) = mpsc::sync_channel(2);
        let live = Arc::new(());
        let _ = self.0.send(Request {
            path: path.clone(),
            tile_side: ctx.input(|i| i.max_texture_side.clamp(1, 1024)) as u32,
            ctx: ctx.clone(),
            live: Arc::downgrade(&live),
            reply,
        });
        Picture {
            path,
            size,
            loading: true,
            error: None,
            tiles: vec![],
            _live: live,
            reply: rx,
        }
    }
}

impl Picture {
    pub fn poll(&mut self, ctx: &egui::Context) {
        if !self.loading {
            return;
        }
        // Limit uploads per frame even when the worker has queued several tiles.
        for _ in 0..2 {
            match self.reply.try_recv() {
                Ok(Part::Size(size)) => self.size = size,
                Ok(Part::Tile(offset, pixels)) => {
                    self.tiles.push(Tile {
                        offset,
                        texture: ctx.load_texture(
                            "viewer-tile",
                            pixels,
                            egui::TextureOptions::LINEAR,
                        ),
                    });
                }
                Ok(Part::End(result)) => {
                    self.loading = false;
                    self.error = result.err();
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.loading = false;
                    self.error = Some("圖片載入已中斷".into());
                    return;
                }
            }
        }
        ctx.request_repaint();
    }

    pub fn paint(&self, painter: &egui::Painter, rect: egui::Rect, scale: f32) {
        let unit = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
        for tile in &self.tiles {
            let area = egui::Rect::from_min_size(
                rect.min + tile.offset * scale,
                tile.texture.size_vec2() * scale,
            );
            if area.intersects(painter.clip_rect()) {
                painter.image(tile.texture.id(), area, unit, Color32::WHITE);
            }
        }
        if self.loading || self.error.is_some() {
            let message = self.error.as_deref().unwrap_or("載入中…");
            let region = rect.intersect(painter.clip_rect());
            if region.is_positive() {
                let text = painter.layout(
                    message.to_owned(),
                    egui::FontId::proportional(15.),
                    GOLD,
                    region.width().max(30.),
                );
                painter.with_clip_rect(region).galley(
                    region.center() - text.size() / 2.,
                    text,
                    GOLD,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_resolution_tiles_and_stale_loads() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("原圖.png");
        image::RgbaImage::new(2051, 35).save(&path).unwrap();
        let loader = Loader::default();
        let ctx = egui::Context::default();
        let old = loader.load(&ctx, path.clone(), Vec2::ZERO);
        let current = loader.load(&ctx, path, Vec2::ZERO);
        drop(old);
        let mut areas = vec![];
        loop {
            match current.reply.recv_timeout(Duration::from_secs(10)).unwrap() {
                Part::Size(size) => assert_eq!(size, egui::vec2(2051., 35.)),
                Part::Tile(offset, pixels) => areas.push((offset.x as usize, pixels.size)),
                Part::End(result) => {
                    result.unwrap();
                    break;
                }
            }
        }
        assert_eq!(
            areas,
            [(0, [1024, 35]), (1024, [1024, 35]), (2048, [3, 35])]
        );
    }
}
