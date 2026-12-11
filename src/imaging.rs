use crate::{
    model::{CropFrame, CropRecipe, PortraitAsset, Slot},
    storage,
};
use anyhow::{Context, Result, bail};
use image::{
    DynamicImage, GenericImageView, ImageDecoder, ImageFormat, ImageReader, imageops::FilterType,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn decode(path: &Path) -> Result<(DynamicImage, bool)> {
    let mut reader = ImageReader::open(path)?.with_guessed_format()?;
    let png = reader.format() == Some(ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(20000);
    limits.max_image_height = Some(20000);
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok((image, png))
}
pub fn crop_rect(size: (u32, u32), slot: Slot, frame: CropFrame) -> (u32, u32, u32, u32) {
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let (tw, th) = slot.size();
    let ratio = tw as f32 / th as f32;
    let zoom = if frame.zoom.is_finite() {
        frame.zoom.clamp(1.0, 10.0)
    } else {
        1.0
    };
    let cw = w.min(h * ratio) / zoom;
    let ch = cw / ratio;
    let cx = if frame.x.is_finite() {
        frame.x.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let cy = if frame.y.is_finite() {
        frame.y.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let iw = (cw.round() as u32).clamp(1, size.0.max(1));
    let ih = (ch.round() as u32).clamp(1, size.1.max(1));
    let x = ((cx * w - iw as f32 / 2.0).max(0.0) as u32).min(size.0.saturating_sub(iw));
    let y = ((cy * h - ih as f32 / 2.0).max(0.0) as u32).min(size.1.saturating_sub(ih));
    (x, y, iw, ih)
}
pub fn render_crop(image: &DynamicImage, slot: Slot, frame: CropFrame) -> DynamicImage {
    let (x, y, w, h) = crop_rect(image.dimensions(), slot, frame);
    let (tw, th) = slot.size();
    image
        .crop_imm(x, y, w, h)
        .resize_exact(tw, th, FilterType::Lanczos3)
}
pub fn create_portrait(dir: &Path, name: &str, recipe: &CropRecipe) -> Result<PathBuf> {
    storage::validate_name(name)?;
    let (image, _) = decode(&recipe.original)?;
    let id = uuid::Uuid::new_v4().to_string();
    let workspace = dir.join("library").join(format!("{name}-{id}"));
    fs::create_dir_all(&workspace)?;
    let result = (|| {
        let original = workspace.join("original.source");
        fs::copy(&recipe.original, &original)?;
        let stored = CropRecipe {
            original: PathBuf::from("original.source"),
            frames: recipe.frames,
        };
        storage::write_json(&workspace.join("recipe.json"), &stored)?;
        for slot in Slot::ALL {
            render_crop(&image, slot, recipe.frames[slot.index()])
                .save_with_format(workspace.join(slot.name()), ImageFormat::Png)?;
        }
        Ok(workspace.clone())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&workspace);
    }
    result
}

/// Resolve both portable recipes and the absolute paths saved by version 0.1.
pub fn load_recipe(path: &Path) -> Result<CropRecipe> {
    let mut recipe: CropRecipe = storage::read_json(path)?;
    let parent = path.parent().context("裁切設定缺少目錄")?;
    let owned_original = parent.join("original.source");
    if owned_original.is_file() {
        recipe.original = owned_original;
    } else if recipe.original.is_relative() {
        if recipe
            .original
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            bail!("裁切原圖路徑不可跳脫肖像組");
        }
        recipe.original = parent.join(&recipe.original);
    }
    storage::ensure_safe_path(&recipe.original)?;
    Ok(recipe)
}
pub fn normalize_asset(dir: &Path, asset: &PortraitAsset) -> Result<PathBuf> {
    if asset.is_original() {
        bail!("原圖請使用裁切製作");
    }
    let name = asset
        .path
        .file_name()
        .context("缺少名稱")?
        .to_string_lossy();
    let workspace = dir
        .join("library")
        .join(format!("{}-{}", name, uuid::Uuid::new_v4()));
    fs::create_dir_all(&workspace)?;
    let result = (|| {
        for slot in Slot::ALL {
            if let Some(info) = &asset.slots[slot.index()] {
                let (img, _) = decode(&info.path)?;
                img.save_with_format(workspace.join(slot.name()), ImageFormat::Png)?;
            }
        }
        Ok(workspace.clone())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&workspace);
    }
    result
}
