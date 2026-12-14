use super::*;

// Read individual events so smooth scrolling cannot continue after switching slots.
fn amount(events: &[egui::Event]) -> f32 {
    events
        .iter()
        .map(|event| match event {
            egui::Event::MouseWheel {
                unit,
                delta,
                modifiers,
            } if !modifiers.command && !modifiers.ctrl => match unit {
                egui::MouseWheelUnit::Point => delta.y / 40.0,
                egui::MouseWheelUnit::Line | egui::MouseWheelUnit::Page => delta.y,
            },
            _ => 0.0,
        })
        .sum()
}

pub(super) fn steps(ui: &egui::Ui) -> f32 {
    ui.input(|i| amount(&i.events))
}

pub(super) fn crop(frame: &mut CropFrame, steps: f32) {
    frame.zoom = (frame.zoom + steps * 0.1).clamp(1.0, 10.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_preserves_center_and_other_crops_and_matches_slider() {
        let mut frames = [CropFrame {
            x: 0.21,
            y: 0.78,
            zoom: 2.0,
        }; 3];
        let ev = |unit, y| egui::Event::MouseWheel {
            unit,
            delta: egui::vec2(0., y),
            modifiers: egui::Modifiers::NONE,
        };
        crop(
            &mut frames[1],
            amount(&[ev(egui::MouseWheelUnit::Line, 1.)]),
        );
        let slider = CropFrame {
            zoom: 2.1,
            ..frames[0]
        };
        assert_eq!(
            imaging::crop_rect((2000, 4000), Slot::Medium, frames[1]),
            imaging::crop_rect((2000, 4000), Slot::Medium, slider)
        );
        crop(
            &mut frames[1],
            amount(&[
                ev(egui::MouseWheelUnit::Point, -10.),
                ev(egui::MouseWheelUnit::Line, -0.25),
            ]),
        );
        assert!((frames[1].zoom - 2.05).abs() < 1e-5);
        crop(&mut frames[1], 1000.);
        assert_eq!(frames[1].zoom, 10.);
        crop(&mut frames[1], -1000.);
        assert_eq!(frames.map(|f| f.zoom), [2., 1., 2.]);
        assert_eq!((frames[1].x, frames[1].y), (0.21, 0.78));
    }
}
