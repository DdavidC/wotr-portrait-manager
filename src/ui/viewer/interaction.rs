use super::*;
use eframe::App;
use egui::Event as Input;
use egui::{Key, Pos2, RawInput, Rect};
use image::RgbImage;

fn fixture(dir: &Path) -> Vec<PortraitAsset> {
    let source = dir.join("source");
    let pack = source.join("A pack");
    let broken = source.join("B pack");
    fs::create_dir_all(&pack).unwrap();
    fs::create_dir_all(&broken).unwrap();
    for slot in Slot::ALL {
        let (w, h) = slot.size();
        RgbImage::new(w, h).save(pack.join(slot.name())).unwrap();
    }
    let original = pack.join("original.source");
    RgbImage::new(400, 700)
        .save_with_format(&original, image::ImageFormat::Png)
        .unwrap();
    storage::write_json(
        &pack.join("recipe.json"),
        &CropRecipe {
            original: dir.join("obsolete.png"),
            frames: [CropFrame::default(); 3],
        },
    )
    .unwrap();
    fs::write(broken.join(Slot::Medium.name()), b"broken").unwrap();
    RgbImage::new(25, 30)
        .save(broken.join(Slot::Small.name()))
        .unwrap();
    RgbImage::new(300, 300).save(source.join("C.png")).unwrap();
    scan::scan(
        &[SourceRoot {
            id: "fixture".into(),
            path: source,
        }],
        &[],
        &dir.join("app/thumbnails"),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap()
    .assets
}

fn key(key: Key) -> Input {
    Input::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

fn pointer(pos: Pos2, pressed: bool) -> Input {
    Input::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn render(ctx: &egui::Context, app: &mut PortraitApp, events: Vec<Input>) -> egui::FullOutput {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1360., 860.))),
        events,
        ..Default::default()
    };
    ctx.run(input, |ctx| {
        app.update(ctx, &mut eframe::Frame::_new_kittest())
    })
}

fn app(ctx: &egui::Context, root: &Path, assets: Vec<PortraitAsset>) -> PortraitApp {
    let dir = root.join("app");
    let state = AppState {
        assets,
        game_data: root.join("game"),
        game_install: root.join("install"),
        ..Default::default()
    };
    let lock = fs::File::create(dir.join("lock")).unwrap();
    PortraitApp::new(
        &eframe::CreationContext::_new_kittest(ctx.clone()),
        dir,
        state,
        lock,
    )
}

#[test]
fn wheel_only_changes_the_active_crop_over_the_editor_image() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    fs::create_dir(dir.path().join("app")).unwrap();
    let mut app = app(&ctx, dir.path(), vec![]);
    let texture = ctx.load_texture(
        "editor-test",
        egui::ColorImage::filled([80, 110], Color32::WHITE),
        egui::TextureOptions::LINEAR,
    );
    app.page = 1;
    app.editor = Some(Editor {
        name: "測試".into(),
        texture,
        dimensions: (800, 1100),
        slot: Slot::Small,
        recipe: CropRecipe {
            original: dir.path().join("image.png"),
            frames: [CropFrame::default(); 3],
        },
    });
    render(&ctx, &mut app, vec![]);
    let out = render(&ctx, &mut app, vec![]);
    let rect = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Rect(r) if r.stroke.color == GOLD && r.stroke.width == 3. => Some(r.rect),
            _ => None,
        })
        .unwrap();
    let scroll = |pos| {
        vec![
            Input::PointerMoved(pos),
            Input::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0., 1.),
                modifiers: egui::Modifiers::NONE,
            },
        ]
    };
    render(&ctx, &mut app, scroll(rect.center()));
    render(&ctx, &mut app, scroll(egui::pos2(1250., 620.)));
    assert_eq!(
        app.editor.unwrap().recipe.frames.map(|f| f.zoom),
        [1., 1., 1.1]
    );
}

#[test]
fn group_layout_detail_recipe_and_broken_siblings() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let loader = Loader::default();
    let assets = fixture(dir.path());
    let mut view = Viewer::new(&ctx, &loader, assets, 0);
    assert_eq!(view.mode, Mode::Group);
    assert_eq!(
        dimensions(&view.panels),
        egui::vec2(692. + 330. + 185. + 2. * GAP, 1024.)
    );
    assert!(view.original.as_ref().unwrap().ends_with("original.source"));
    view.change(&ctx, &loader, Mode::Original);
    assert!(
        view.panels[0]
            .picture
            .as_ref()
            .unwrap()
            .path
            .ends_with("original.source")
    );
    view.change(&ctx, &loader, Mode::Detail(Slot::Medium));
    assert_eq!(dimensions(&view.panels), egui::vec2(330., 432.));
    view.camera.zoom = Some(2.);
    view.page(&ctx, &loader, 1);
    assert!(view.camera.zoom.is_none() && view.original.is_err());
    assert!(view.panels[0].picture.is_none());
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    for panel in &mut view.panels[1..] {
        let pic = panel.picture.as_mut().unwrap();
        while pic.loading {
            assert!(std::time::Instant::now() < deadline);
            pic.poll(&ctx);
            std::thread::yield_now();
        }
    }
    assert!(view.panels[1].picture.as_ref().unwrap().error.is_some());
    assert!(view.panels[2].caption().contains("非標準尺寸"));
    assert_eq!(view.panels[2].size(), egui::vec2(25., 30.));
}

#[test]
fn double_click_navigation_drag_and_escape_preserve_gallery() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), fixture(dir.path()));
    app.search = " pack".into();
    let ids = app
        .state
        .assets
        .iter()
        .take(2)
        .map(|a| a.id.clone())
        .collect::<HashSet<_>>();
    app.source.selection = ids.clone();
    render(&ctx, &mut app, vec![]);
    let out = render(&ctx, &mut app, vec![]);
    // Locate the first card from the rendered gallery instead of assuming a theme or font.
    let card = out
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Rect(r) if r.fill == Color32::from_rgb(56, 49, 37) => {
                Some(r.rect.center())
            }
            _ => None,
        })
        .unwrap();
    for _ in 0..2 {
        render(
            &ctx,
            &mut app,
            vec![Input::PointerMoved(card), pointer(card, true)],
        );
        render(&ctx, &mut app, vec![pointer(card, false)]);
    }
    let view = app.viewer.as_ref().unwrap();
    assert_eq!(
        view.assets.len(),
        2,
        "query={} paths={:?}",
        app.search,
        view.assets.iter().map(|a| &a.path).collect::<Vec<_>>()
    );
    assert_eq!(view.index, 0);
    render(&ctx, &mut app, vec![key(Key::Num1)]);
    assert_eq!(app.viewer.as_ref().unwrap().camera.zoom, Some(1.));
    let pos = egui::pos2(400., 360.);
    render(
        &ctx,
        &mut app,
        vec![Input::PointerMoved(pos), pointer(pos, true)],
    );
    let end = pos + egui::vec2(50., 25.);
    render(&ctx, &mut app, vec![Input::PointerMoved(end)]);
    render(&ctx, &mut app, vec![pointer(end, false)]);
    let view = app.viewer.as_ref().unwrap();
    assert_eq!(view.mode, Mode::Group);
    assert_ne!(view.camera.pan, Vec2::ZERO);
    render(&ctx, &mut app, vec![pointer(end, true)]);
    render(&ctx, &mut app, vec![pointer(end, false)]);
    assert_eq!(app.viewer.as_ref().unwrap().mode, Mode::Detail(Slot::Full));
    for (k, expected) in [
        (Key::ArrowLeft, 0),
        (Key::ArrowRight, 1),
        (Key::ArrowRight, 1),
        (Key::ArrowLeft, 0),
    ] {
        render(&ctx, &mut app, vec![key(k)]);
        assert_eq!(app.viewer.as_ref().unwrap().index, expected);
    }
    render(&ctx, &mut app, vec![key(Key::Escape)]);
    assert!(app.viewer.is_none());
    assert_eq!(app.search, " pack");
    assert_eq!(app.source.selection, ids);
}

#[test]
fn native_zoom_renders_all_slots_at_physical_size() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let loader = Loader::default();
    let mut view = Viewer::new(&ctx, &loader, fixture(dir.path()), 0);
    for dpi in [1., 1.25, 1.5, 2.] {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1600., 1200.))),
            events: vec![key(Key::Num1)],
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(dpi);
        let output = ctx.run(input, |ctx| {
            view.show(ctx, &loader, false);
        });
        let dimensions: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.fill == Color32::from_rgb(32, 37, 44) => Some((
                    (r.rect.width() * dpi).round() as u32,
                    (r.rect.height() * dpi).round() as u32,
                )),
                _ => None,
            })
            .collect();
        assert_eq!(dimensions, Slot::ALL.map(Slot::size));
    }
}

#[test]
fn scrolled_gallery_stays_in_place_after_viewer() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let sample = fixture(dir.path()).pop().unwrap();
    let assets = (0..60)
        .map(|i| PortraitAsset {
            id: format!("id{i}"),
            label: format!("image{i:02}"),
            ..sample.clone()
        })
        .collect();
    let mut app = app(&ctx, dir.path(), assets);
    let labels = |out: egui::FullOutput| {
        out.shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text().starts_with("image") => {
                    Some((t.galley.text().to_owned(), t.pos.y.round() as i32))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let first = labels(render(&ctx, &mut app, vec![]));
    render(
        &ctx,
        &mut app,
        vec![
            Input::PointerMoved(egui::pos2(500., 430.)),
            Input::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0., -22.),
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    for _ in 0..45 {
        render(&ctx, &mut app, vec![]);
    }
    let scrolled = labels(render(&ctx, &mut app, vec![]));
    assert!(!scrolled.is_empty() && scrolled != first);
    app.view_request = Some("id10".into());
    render(&ctx, &mut app, vec![]);
    assert!(app.viewer.is_some());
    render(&ctx, &mut app, vec![key(Key::ArrowRight)]);
    render(&ctx, &mut app, vec![key(Key::Escape)]);
    assert_eq!(labels(render(&ctx, &mut app, vec![])), scrolled);
}
