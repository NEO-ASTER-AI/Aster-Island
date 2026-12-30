#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use cpui::{App, Appearance, Color, IconName as I, Options, Rect, Ui};

const COMPACT_SIZE: (f32, f32) = (320.0, 60.0);
const EXPANDED_SIZE: (f32, f32) = (380.0, 240.0);
const TOP_MARGIN: f32 = 12.0;
const ACCENT: u32 = 0x8b5cf6;

struct Island {
    expanded: bool,
    playing: bool,
    applied_size: Option<(f32, f32)>,
}

impl Default for Island {
    fn default() -> Self {
        Self {
            expanded: false,
            playing: true,
            applied_size: None,
        }
    }
}

impl Island {
    fn size(&self) -> (f32, f32) {
        if self.expanded {
            EXPANDED_SIZE
        } else {
            COMPACT_SIZE
        }
    }

    fn sync_window(&mut self, ui: &mut Ui<'_>) {
        let size = self.size();
        if self.applied_size == Some(size) {
            return;
        }
        ui.set_window_size(size.0, size.1);
        if let Some(monitor) = ui.window_monitor() {
            let (x, y) = top_center(monitor.work_area, size.0);
            ui.set_window_position(x, y);
        }
        self.applied_size = Some(size);
    }

    fn compact_view(&mut self, ui: &mut Ui<'_>) {
        ui.row().fill().gap(10).items_center().children(|ui| {
            artwork(ui, 34.0);
            ui.column().gap(1).children(|ui| {
                ui.text("Midnight City").text_sm().font_semibold();
                ui.text(if self.playing {
                    "Now playing"
                } else {
                    "Paused"
                })
                .text_sm()
                .muted();
            });
            ui.spacer();
            let playback = if self.playing { "Pause" } else { "Play" };
            let playback_icon = if self.playing { I::Pause } else { I::Play };
            if ui
                .button(playback)
                .icon(playback_icon)
                .icon_only()
                .small()
                .ghost()
                .tooltip(playback)
                .clicked()
            {
                self.playing = !self.playing;
            }
            if ui
                .button("Expand")
                .icon(I::ChevronDown)
                .icon_only()
                .small()
                .ghost()
                .tooltip("Expand the island")
                .clicked()
            {
                self.expanded = true;
            }
        });
    }

    fn expanded_view(&mut self, ui: &mut Ui<'_>) {
        ui.row().w_fill().items_center().children(|ui| {
            ui.text("Now playing").font_semibold();
            ui.spacer();
            if ui
                .button("Collapse")
                .icon(I::ChevronUp)
                .icon_only()
                .small()
                .ghost()
                .tooltip("Collapse the island")
                .clicked()
            {
                self.expanded = false;
            }
        });
        ui.row().gap(14).items_center().children(|ui| {
            artwork(ui, 64.0);
            ui.column().gap(4).children(|ui| {
                ui.text("Midnight City").font_semibold();
                ui.text("M83").text_sm().muted();
                ui.text(if self.playing { "Playing" } else { "Paused" })
                    .text_sm()
                    .text_color(Color::hex(ACCENT));
            });
        });
        ui.text("Demo activity · local state only")
            .text_sm()
            .muted();
        ui.row().w_fill().gap(8).children(|ui| {
            let playback = if self.playing { "Pause" } else { "Play" };
            let playback_icon = if self.playing { I::Pause } else { I::Play };
            if ui
                .button(playback)
                .icon(playback_icon)
                .primary()
                .w_fill()
                .clicked()
            {
                self.playing = !self.playing;
            }
            if ui.button("Quit").ghost().clicked() {
                ui.close_window();
            }
        });
    }
}

impl App for Island {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.sync_window(ui);
        let (padding, gap, radius) = if self.expanded {
            (16.0, 12.0, 26.0)
        } else {
            (8.0, 0.0, 30.0)
        };
        ui.column()
            .fill()
            .p(padding)
            .gap(gap)
            .rounded(radius)
            .bg(Color::hex(0x0d1117))
            .border(1, Color::hex(0x293140))
            .text_color(Color::hex(0xf5f7fa))
            .children(|ui| {
                if self.expanded {
                    self.expanded_view(ui);
                } else {
                    self.compact_view(ui);
                }
            });
    }
}

fn artwork(ui: &mut Ui<'_>, size: f32) {
    ui.row()
        .size(size, size)
        .center()
        .rounded(size / 3.0)
        .bg(Color::hex(ACCENT).alpha(0.18))
        .children(|ui| {
            ui.icon(I::Music)
                .size(size * 0.5)
                .text_color(Color::hex(ACCENT));
        });
}

fn top_center(work_area: Rect, window_width: f32) -> (f32, f32) {
    let free_width = (work_area.w - window_width).max(0.0);
    (work_area.x + free_width / 2.0, work_area.y + TOP_MARGIN)
}

fn options() -> Options {
    Options::new("Aster Island")
        .size(COMPACT_SIZE.0, COMPACT_SIZE.1)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .appearance(Appearance::Dark)
}

fn main() -> Result<(), cpui::Error> {
    cpui::run(options(), Island::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui_test::{Harness, Role, Setup};

    #[test]
    fn window_is_a_topmost_transparent_overlay() {
        let options = options();
        assert_eq!(options.size, COMPACT_SIZE);
        assert!(options.transparent);
        assert!(options.always_on_top);
        assert!(options.skip_taskbar);
        assert!(!options.decorations);
        assert!(!options.resizable);
    }

    #[test]
    fn placement_uses_the_current_monitor_work_area() {
        let area = Rect::new(1920.0, 40.0, 1280.0, 1000.0);
        assert_eq!(top_center(area, 320.0), (2400.0, 52.0));
        assert_eq!(
            top_center(Rect::new(0.0, 0.0, 200.0, 800.0), 320.0),
            (0.0, 12.0)
        );
    }

    #[test]
    fn playback_expand_collapse_and_quit_work() {
        let mut window = Harness::with(
            Setup::new().size(COMPACT_SIZE.0, COMPACT_SIZE.1),
            Island::default(),
        );
        assert_eq!(window.output().window_size, Some(COMPACT_SIZE));

        window.click(Role::Button, "Pause");
        assert!(!window.app.playing);
        window.click(Role::Button, "Play");
        assert!(window.app.playing);

        let output = window.click(Role::Button, "Expand");
        assert_eq!(output.window_size, Some(EXPANDED_SIZE));
        assert!(window.app.expanded);
        window.resize(EXPANDED_SIZE.0, EXPANDED_SIZE.1);

        let output = window.click(Role::Button, "Collapse");
        assert_eq!(output.window_size, Some(COMPACT_SIZE));
        assert!(!window.app.expanded);

        window.click(Role::Button, "Expand");
        window.resize(EXPANDED_SIZE.0, EXPANDED_SIZE.1);
        assert!(window.click(Role::Button, "Quit").close_window);
    }
}
