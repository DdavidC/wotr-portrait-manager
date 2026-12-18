//! Create an isolated local fixture for visual/manual testing. Never uses the real game folder.
use anyhow::Result;
use image::{ImageFormat, Rgb, RgbImage};
use std::{fs, sync::atomic::AtomicBool};
use wotr_portrait_manager::{imaging, model::*, scan, storage};

fn main() -> Result<()> {
    let root = std::env::current_dir()?.join("target/smoke");
    let app = root.join("app");
    let source = root.join("sources");
    let game = root.join("game-data");
    fs::create_dir_all(&source)?;
    fs::create_dir_all(game.join("Portraits/CustomNpcPortraits - 骑士指挥官"))?;
    fs::create_dir_all(game.join("Portraits - Npc/Aranka"))?;
    fs::create_dir_all(root.join("fake-install/Mods"))?;
    let original = source.join("晨曦原圖.png");
    let img = RgbImage::from_fn(800, 1100, |x, y| {
        let circle = (x as i32 - 400).pow(2) + (y as i32 - 280).pow(2) < 145_i32.pow(2);
        if circle {
            Rgb([220, 180, 110])
        } else if (x as i32 - 400).abs() < (y as i32 - 350).max(0) / 2 {
            Rgb([70, 100, 125])
        } else {
            Rgb([
                (20 + y / 18) as u8,
                (30 + x / 15) as u8,
                (55 + y / 20) as u8,
            ])
        }
    });
    img.save_with_format(&original, ImageFormat::Png)?;
    for (name, offset) in [
        ("晨曦騎士", 0),
        ("森林守衛", 40),
        ("Portraits - Npc/Aranka", 80),
        ("Portraits/CustomNpcPortraits - Arueshalae/Old Version", 120),
    ] {
        let dest = source.join(name);
        fs::create_dir_all(&dest)?;
        let image = image::DynamicImage::ImageRgb8(img.clone()).huerotate(offset);
        for slot in Slot::ALL {
            imaging::render_crop(&image, slot, CropFrame::default())
                .save_with_format(dest.join(slot.name()), ImageFormat::Png)?;
        }
    }
    let archive = root.join("organized");
    let incomplete = source.join("檢視測試/缺件與損壞");
    fs::create_dir_all(&incomplete)?;
    fs::write(incomplete.join(Slot::Full.name()), b"not an image")?;
    img.save(incomplete.join(Slot::Medium.name()))?;
    let made = source.join("晨曦騎士");
    for (folder, slots) in [
        ("Portraits/Camellia", &Slot::ALL[..]),
        ("Portraits/CustomNpcPortraits - Camellia", &Slot::ALL[..]),
        ("Portraits/缺件示例", &[Slot::Medium][..]),
        ("Portraits - Npc/Aranka", &[Slot::Medium][..]),
    ] {
        let to = game.join(folder);
        fs::create_dir_all(&to)?;
        for slot in slots {
            fs::copy(made.join(slot.name()), to.join(slot.name()))?;
        }
    }
    fs::create_dir_all(game.join("Portraits - Npc/異常示例"))?;
    fs::write(game.join("Portraits - Npc/異常示例/Medium.png"), b"bad")?;
    fs::create_dir_all(game.join("Portraits - Npc/空目錄"))?;
    fs::copy(&original, made.join("original.source"))?;
    storage::write_json(
        &made.join("recipe.json"),
        &CropRecipe {
            original: "original.source".into(),
            frames: [CropFrame::default(); 3],
        },
    )?;
    fs::create_dir_all(archive.join("角色分類"))?;
    fs::create_dir_all(source.join("晨曦騎士/附帶空目錄"))?;
    fs::write(
        source.join("晨曦騎士/說明.txt"),
        "這份說明會隨肖像組一起移動。",
    )?;
    let sources = vec![
        SourceRoot {
            id: "smoke-source".into(),
            path: source,
        },
        SourceRoot {
            id: "organized-source".into(),
            path: archive,
        },
    ];
    let assets = scan::scan(
        &sources,
        &[],
        &app.join("thumbnails"),
        &AtomicBool::new(false),
        |_| {},
    )?
    .assets;
    let state = AppState {
        game_data: game,
        game_install: root.join("fake-install"),
        sources,
        assets,
        ..Default::default()
    };
    storage::write_json(&app.join("state.json"), &state)?;
    println!("Isolated app data: {}", app.display());
    Ok(())
}
