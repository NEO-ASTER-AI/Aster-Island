#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::time::Duration;

use cpui::{App, Appearance, Color, IconName as I, Key, Options, Rect, Ui};

const COMPACT_SIZE: (f32, f32) = (320.0, 60.0);
const EXPANDED_SIZE: (f32, f32) = (380.0, 240.0);
const TOP_MARGIN: f32 = 12.0;
const HOVER_OPEN_DELAY: Duration = Duration::from_millis(300);
const HOVER_CLOSE_DELAY: Duration = Duration::from_millis(400);
const ACCENT: u32 = 0x8b5cf6;

type AreaKey = (f32, f32, f32, f32);

#[derive(Debug, PartialEq, Eq)]
enum FocusTarget {
    Expand,
    Collapse,
}

struct Island {
    expanded: bool,
    locked: bool,
    playing: bool,
    hovered: bool,
    hover_started: Option<Duration>,
    left_at: Option<Duration>,
    pending_focus: Option<FocusTarget>,
    applied_size: Option<(f32, f32)>,
    applied_work_area: Option<AreaKey>,
}

impl Default for Island {
    fn default() -> Self {
        Self {
            expanded: false,
            locked: false,
            playing: true,
            hovered: false,
            hover_started: None,
            left_at: None,
            pending_focus: None,
            applied_size: None,
            applied_work_area: None,
        }
    }
}

impl Island {
    fn size(&self, text_scale: f32) -> (f32, f32) {
        island_size(self.expanded, text_scale)
    }

    fn expand_locked(&mut self) {
        self.expanded = true;
        self.locked = true;
        self.hover_started = None;
        self.left_at = None;
        self.pending_focus = Some(FocusTarget::Collapse);
    }

    fn collapse_and_unlock(&mut self) {
        self.expanded = false;
        self.locked = false;
        self.hover_started = None;
        self.left_at = None;
        self.pending_focus = Some(FocusTarget::Expand);
    }

    fn tick_timers(&mut self, now: Duration) {
        if !self.expanded
            && self.hovered
            && let Some(started) = self.hover_started
            && now.saturating_sub(started) >= HOVER_OPEN_DELAY
        {
            self.expanded = true;
            self.locked = false;
            self.hover_started = None;
            self.left_at = None;
        }
        if self.expanded
            && !self.locked
            && !self.hovered
            && let Some(left) = self.left_at
            && now.saturating_sub(left) >= HOVER_CLOSE_DELAY
        {
            self.expanded = false;
            self.locked = false;
            self.left_at = None;
        }
    }

    fn update_hover(&mut self, hovered: bool, now: Duration) {
        if hovered == self.hovered {
            return;
        }
        self.hovered = hovered;
        if hovered {
            self.left_at = None;
            if !self.expanded {
                self.hover_started = Some(now);
            }
        } else {
            self.hover_started = None;
            if self.expanded && !self.locked {
                self.left_at = Some(now);
            }
        }
    }

    fn schedule_hover_wakeup(&self, ui: &mut Ui<'_>, now: Duration) {
        let delay = if !self.expanded && self.hovered {
            self.hover_started
                .map(|started| HOVER_OPEN_DELAY.saturating_sub(now.saturating_sub(started)))
        } else if self.expanded && !self.locked && !self.hovered {
            self.left_at
                .map(|left| HOVER_CLOSE_DELAY.saturating_sub(now.saturating_sub(left)))
        } else {
            None
        };
        if let Some(delay) = delay {
            ui.request_repaint_after(delay);
        }
    }

    fn sync_window(&mut self, ui: &mut Ui<'_>, size: (f32, f32), work_area: Option<Rect>) {
        let plan = plan_window_sync(size, work_area, self.applied_size, self.applied_work_area);
        if let Some((w, h)) = plan.set_size {
            ui.set_window_size(w, h);
        }
        if let Some((x, y)) = plan.set_position {
            ui.set_window_position(x, y);
        }
        self.applied_size = plan.applied_size;
        self.applied_work_area = plan.applied_work_area;
    }

    fn frame(&mut self, ui: &mut Ui<'_>, work_area: Option<Rect>) {
        let now = ui.elapsed();
        self.tick_timers(now);
        if self.expanded && ui.take_key(Key::Escape) {
            self.collapse_and_unlock();
        }
        let content_size = self.size(ui.theme().text_scale);
        let fit = fit_scale(content_size, work_area);
        let window_size = scaled_window_size(content_size, fit);
        self.sync_window(ui, window_size, work_area);

        let (padding, gap, radius) = if self.expanded {
            (16.0, 12.0, 26.0)
        } else {
            (8.0, 0.0, 30.0)
        };
        let (_, root) = ui.stack().fill().scale(fit).children(|ui| {
            ui.column()
                .size(content_size.0, content_size.1)
                .p(padding)
                .gap(gap)
                .rounded(radius)
                .bg(Color::hex(0x0d1117))
                .border(1, Color::hex(0x293140))
                .text_color(Color::hex(0xf5f7fa))
                .children_with_response(|ui| {
                    if self.expanded {
                        ui.key("expanded", |ui| self.expanded_view(ui));
                    } else {
                        ui.key("compact", |ui| self.compact_view(ui));
                    }
                })
        });
        self.update_hover(root.hovered(), now);
        self.schedule_hover_wakeup(ui, now);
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
            if ui.button(playback).small().ghost().clicked() {
                self.playing = !self.playing;
            }
            let expand = ui
                .button("Expand")
                .icon(I::ChevronDown)
                .small()
                .ghost()
                .response();
            if self.pending_focus.as_ref() == Some(&FocusTarget::Expand) {
                ui.focus(&expand);
                self.pending_focus = None;
            }
            if expand.clicked() {
                self.expand_locked();
            }
        });
    }

    fn expanded_view(&mut self, ui: &mut Ui<'_>) {
        ui.row().w_fill().items_center().children(|ui| {
            ui.text("Now playing").font_semibold();
            ui.spacer();
            let collapse = ui
                .button("Collapse")
                .icon(I::ChevronUp)
                .small()
                .ghost()
                .response();
            if self.pending_focus.as_ref() == Some(&FocusTarget::Collapse) {
                ui.focus(&collapse);
                self.pending_focus = None;
            }
            if collapse.clicked() {
                self.collapse_and_unlock();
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
        let work_area = ui.window_monitor().map(|monitor| monitor.work_area);
        self.frame(ui, work_area);
    }
}

fn island_size(expanded: bool, text_scale: f32) -> (f32, f32) {
    let (w, h) = if expanded {
        EXPANDED_SIZE
    } else {
        COMPACT_SIZE
    };
    (w * text_scale, h * text_scale)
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

/// Ratio applied by `Container::scale` to the pre-fit content box so the fitted window
/// still fits `work_area` (including `TOP_MARGIN` above it). Normal screens keep `1.0`.
fn fit_scale(content_size: (f32, f32), work_area: Option<Rect>) -> f32 {
    let Some(area) = work_area else {
        return 1.0;
    };
    let avail_w = area.w.max(1.0);
    let avail_h = (area.h - TOP_MARGIN).max(1.0);
    (avail_w / content_size.0)
        .min(avail_h / content_size.1)
        .clamp(0.05, 1.0)
}

fn scaled_window_size(content_size: (f32, f32), fit: f32) -> (f32, f32) {
    (content_size.0 * fit, content_size.1 * fit)
}

#[derive(Debug, PartialEq)]
struct WindowSyncPlan {
    set_size: Option<(f32, f32)>,
    set_position: Option<(f32, f32)>,
    applied_size: Option<(f32, f32)>,
    applied_work_area: Option<AreaKey>,
}

fn plan_window_sync(
    size: (f32, f32),
    work_area: Option<Rect>,
    applied_size: Option<(f32, f32)>,
    applied_work_area: Option<AreaKey>,
) -> WindowSyncPlan {
    let set_size = if applied_size == Some(size) {
        None
    } else {
        Some(size)
    };
    let next_size = if set_size.is_some() {
        Some(size)
    } else {
        applied_size
    };
    let mut next_work_area = None;
    let mut set_position = None;
    if let Some(area) = work_area {
        let key = (area.x, area.y, area.w, area.h);
        if applied_work_area != Some(key) || set_size.is_some() {
            set_position = Some(top_center(area, size.0));
        }
        // macOS setContentSize anchors the bottom-left origin, moving the top-left after
        // a same-frame set_position. Keep position unconfirmed for the next frame; only
        // commit it once no resize was requested this frame.
        if set_size.is_none() {
            next_work_area = Some(key);
        }
    }
    WindowSyncPlan {
        set_size,
        set_position,
        applied_size: next_size,
        applied_work_area: next_work_area,
    }
}

fn options() -> Options {
    Options::new("Aster Island")
        .size(COMPACT_SIZE.0, COMPACT_SIZE.1)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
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
        assert!(!options.focused);
        assert_eq!(options.text_scale, cpui::TextScale::System);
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
    fn window_sync_separates_size_and_position_caches() {
        let area_a = Rect::new(0.0, 0.0, 1920.0, 1040.0);
        let size = (320.0, 60.0);

        // Missing monitor: resize is applied, position must stay unapplied.
        let first = plan_window_sync(size, None, None, None);
        assert_eq!(first.set_size, Some(size));
        assert_eq!(first.set_position, None);
        assert_eq!(first.applied_size, Some(size));
        assert_eq!(first.applied_work_area, None);

        // Monitor appears with unchanged size: position is still sent once.
        let retry = plan_window_sync(
            size,
            Some(area_a),
            first.applied_size,
            first.applied_work_area,
        );
        assert_eq!(retry.set_size, None);
        assert_eq!(retry.set_position, Some((800.0, 12.0)));

        // Steady state: neither resize nor move.
        let idle = plan_window_sync(
            size,
            Some(area_a),
            retry.applied_size,
            retry.applied_work_area,
        );
        assert_eq!(idle.set_size, None);
        assert_eq!(idle.set_position, None);

        // Work area changes with the same window size (taskbar moved to top).
        let area_b = Rect::new(0.0, 48.0, 1920.0, 992.0);
        let moved_work_area = plan_window_sync(
            size,
            Some(area_b),
            idle.applied_size,
            idle.applied_work_area,
        );
        assert_eq!(moved_work_area.set_size, None);
        assert_eq!(moved_work_area.set_position, Some((800.0, 60.0)));

        // Different monitor origin at the same size.
        let area_c = Rect::new(1920.0, 0.0, 1920.0, 1040.0);
        let moved_monitor = plan_window_sync(
            size,
            Some(area_c),
            idle.applied_size,
            idle.applied_work_area,
        );
        assert_eq!(moved_monitor.set_size, None);
        assert_eq!(moved_monitor.set_position, Some((2720.0, 12.0)));

        // Target size changes on the same work area: position on the resize frame and
        // again on the next frame, then settle without further requests.
        let expanded = (380.0, 240.0);
        let resized = plan_window_sync(
            expanded,
            Some(area_c),
            moved_monitor.applied_size,
            moved_monitor.applied_work_area,
        );
        assert_eq!(resized.set_size, Some(expanded));
        assert_eq!(resized.set_position, Some((2690.0, 12.0)));
        assert_eq!(resized.applied_size, Some(expanded));
        assert_eq!(resized.applied_work_area, None);

        let after_resize = plan_window_sync(
            expanded,
            Some(area_c),
            resized.applied_size,
            resized.applied_work_area,
        );
        assert_eq!(after_resize.set_size, None);
        assert_eq!(after_resize.set_position, Some((2690.0, 12.0)));
        assert_eq!(after_resize.applied_size, Some(expanded));
        assert_eq!(
            after_resize.applied_work_area,
            Some((area_c.x, area_c.y, area_c.w, area_c.h))
        );

        let settled = plan_window_sync(
            expanded,
            Some(area_c),
            after_resize.applied_size,
            after_resize.applied_work_area,
        );
        assert_eq!(settled.set_size, None);
        assert_eq!(settled.set_position, None);
        assert_eq!(settled.applied_work_area, after_resize.applied_work_area);

        // Collapse (shrink) follows the same resize -> reposition -> idle sequence.
        let collapsed = plan_window_sync(
            size,
            Some(area_c),
            settled.applied_size,
            settled.applied_work_area,
        );
        assert_eq!(collapsed.set_size, Some(size));
        assert_eq!(collapsed.set_position, Some((2720.0, 12.0)));
        assert_eq!(collapsed.applied_work_area, None);
        let collapsed_next = plan_window_sync(
            size,
            Some(area_c),
            collapsed.applied_size,
            collapsed.applied_work_area,
        );
        assert_eq!(collapsed_next.set_size, None);
        assert_eq!(collapsed_next.set_position, Some((2720.0, 12.0)));
        let collapsed_idle = plan_window_sync(
            size,
            Some(area_c),
            collapsed_next.applied_size,
            collapsed_next.applied_work_area,
        );
        assert_eq!(collapsed_idle.set_size, None);
        assert_eq!(collapsed_idle.set_position, None);
    }

    #[test]
    fn losing_and_regaining_work_area_repositions_once() {
        let area_a = Rect::new(0.0, 25.0, 1920.0, 1015.0);
        let key_a = Some((area_a.x, area_a.y, area_a.w, area_a.h));
        let size = (320.0, 60.0);

        let first = plan_window_sync(size, Some(area_a), None, None);
        assert_eq!(first.set_size, Some(size));
        assert_eq!(first.applied_work_area, None);
        let confirmed = plan_window_sync(size, Some(area_a), first.applied_size, None);
        assert_eq!(confirmed.set_position, Some((800.0, 37.0)));
        assert_eq!(confirmed.applied_work_area, key_a);

        let lost = plan_window_sync(
            size,
            None,
            confirmed.applied_size,
            confirmed.applied_work_area,
        );
        assert_eq!(lost.set_size, None);
        assert_eq!(lost.set_position, None);
        assert_eq!(lost.applied_size, Some(size));
        assert_eq!(lost.applied_work_area, None);

        let restored = plan_window_sync(
            size,
            Some(area_a),
            lost.applied_size,
            lost.applied_work_area,
        );
        assert_eq!(restored.set_size, None);
        assert_eq!(restored.set_position, Some((800.0, 37.0)));
        assert_eq!(restored.applied_work_area, key_a);

        let idle = plan_window_sync(
            size,
            Some(area_a),
            restored.applied_size,
            restored.applied_work_area,
        );
        assert_eq!(idle.set_size, None);
        assert_eq!(idle.set_position, None);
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
        assert_eq!(output.window_size, Some(island_size(true, 1.0)));
        assert!(window.app.expanded);
        assert!(window.app.locked);
        assert_eq!(focused_name(&window).as_deref(), Some("Collapse"));
        window.resize(output.window_size.unwrap().0, output.window_size.unwrap().1);

        let output = window.click(Role::Button, "Collapse");
        assert_eq!(output.window_size, Some(island_size(false, 1.0)));
        assert!(!window.app.expanded);
        assert!(!window.app.locked);
        assert_eq!(focused_name(&window).as_deref(), Some("Expand"));
        window.resize(output.window_size.unwrap().0, output.window_size.unwrap().1);

        window.click(Role::Button, "Expand");
        window.resize(EXPANDED_SIZE.0, EXPANDED_SIZE.1);
        assert!(window.click(Role::Button, "Quit").close_window);
    }

    fn focused_name(window: &Harness<Island>) -> Option<String> {
        window
            .focused()
            .and_then(|element| element.name().map(str::to_owned))
    }

    fn assert_rects_inside_and_disjoint(label: &str, size: (f32, f32), rects: &[Rect]) {
        for rect in rects {
            assert!(
                rect.x >= 0.0
                    && rect.y >= 0.0
                    && rect.right() <= size.0 + 0.01
                    && rect.bottom() <= size.1 + 0.01
                    && rect.w > 0.0
                    && rect.h > 0.0,
                "{label}: rect {rect:?} outside window {size:?}"
            );
        }
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                let overlaps =
                    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom();
                assert!(!overlaps, "{label}: overlapping rects {a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn hover_preview_timing_is_deterministic_and_idle_free() {
        let mut window = Harness::with(
            Setup::new().size(COMPACT_SIZE.0, COMPACT_SIZE.1),
            Island::default(),
        );

        // A brief hover shorter than 300ms never opens a preview.
        window.move_to((20.0, 30.0));
        window.advance(Duration::from_millis(200));
        window.leave();
        window.advance(Duration::from_millis(600));
        assert!(!window.app.expanded);

        // Hover for 299ms stays compact, 300ms opens an unlocked preview.
        window.move_to((20.0, 30.0));
        window.advance(Duration::from_millis(299));
        assert!(!window.app.expanded);
        window.advance(Duration::from_millis(1));
        assert!(window.app.expanded);
        assert!(!window.app.locked);
        assert!(window.find(Role::Button, "Collapse").is_some());

        // Once open with the pointer inside, no timer or continuous repaint spins.
        let settled = window.frame();
        assert!(!settled.repaint);
        assert_eq!(settled.wake, None);

        // Leaving for 399ms keeps the preview open, 400ms closes it.
        let size = window.app.size(1.0);
        window.resize(size.0, size.1);
        window.leave();
        window.advance(Duration::from_millis(399));
        assert!(window.app.expanded);
        window.advance(Duration::from_millis(1));
        assert!(!window.app.expanded);
        assert!(window.find(Role::Button, "Expand").is_some());

        // Re-entering before 400ms cancels the pending close.
        window.move_to((20.0, 30.0));
        window.advance(Duration::from_millis(300));
        assert!(window.app.expanded);
        window.leave();
        window.advance(Duration::from_millis(200));
        window.move_to((20.0, 30.0));
        window.advance(Duration::from_millis(500));
        assert!(window.app.expanded);
    }

    #[test]
    fn locked_preview_survives_leave_and_playback_until_collapse_or_esc() {
        let mut window = Harness::with(
            Setup::new().size(COMPACT_SIZE.0, COMPACT_SIZE.1),
            Island::default(),
        );
        let output = window.click(Role::Button, "Expand");
        assert!(window.app.expanded && window.app.locked);
        let size = output.window_size.unwrap();
        window.resize(size.0, size.1);

        window.leave();
        let idle = window.advance(Duration::from_millis(1000));
        assert!(window.app.expanded && window.app.locked);
        assert!(!idle.repaint);
        assert_eq!(idle.wake, None);
        assert_eq!(idle.window_size, None);
        assert_eq!(idle.window_position, None);

        // Pause inside the locked panel must not unlock it.
        window.click(Role::Button, "Pause");
        assert!(!window.app.playing);
        assert!(window.app.expanded && window.app.locked);
        window.leave();
        window.advance(Duration::from_millis(600));
        assert!(window.app.expanded && window.app.locked);

        // Esc collapses and unlocks.
        window.key(Key::Escape);
        assert!(!window.app.expanded);
        assert!(!window.app.locked);
        assert_eq!(focused_name(&window).as_deref(), Some("Expand"));

        // Collapse button also unlocks so a later leave cannot leave it stuck.
        let output = window.click(Role::Button, "Expand");
        window.resize(output.window_size.unwrap().0, output.window_size.unwrap().1);
        window.click(Role::Button, "Collapse");
        assert!(!window.app.expanded && !window.app.locked);

        // Hover-opened preview (unlocked) closes after leave even if playback was toggled.
        window.leave();
        window.move_to((20.0, 30.0));
        window.advance(Duration::from_millis(300));
        assert!(window.app.expanded && !window.app.locked);
        window.leave();
        window.advance(Duration::from_millis(400));
        assert!(!window.app.expanded);
    }

    #[test]
    fn auto_hover_preview_does_not_retarget_focus_between_views() {
        // Compact Pause focused -> auto hover expand must not move focus to Collapse.
        let mut window = Harness::with(
            Setup::new().size(COMPACT_SIZE.0, COMPACT_SIZE.1),
            Island::default(),
        );
        window.key(Key::Tab);
        assert_eq!(focused_name(&window).as_deref(), Some("Pause"));
        window.move_to((20.0, 30.0));
        window.advance(Duration::from_millis(300));
        assert!(window.app.expanded && !window.app.locked);
        // Focused compact Pause is gone; focus must not silently become Collapse.
        assert_eq!(focused_name(&window), None);
        let size = island_size(true, 1.0);
        window.resize(size.0, size.1);

        // Leaving auto-collapses; the original Pause control regains its own focus id,
        // never Expand, and Enter only toggles playback.
        window.leave();
        window.advance(Duration::from_millis(400));
        assert!(!window.app.expanded);
        assert_eq!(focused_name(&window).as_deref(), Some("Pause"));
        window.key(Key::Enter);
        assert!(!window.app.expanded && !window.app.playing);

        // Reverse direction: focus Collapse inside an unlocked preview, then leave.
        // Focus must not transfer to compact Pause/Play (pressing Enter must not play).
        window.app.playing = true;
        window.move_to((20.0, 30.0));
        window.advance(Duration::from_millis(300));
        assert!(window.app.expanded && !window.app.locked);
        let size = island_size(true, 1.0);
        window.resize(size.0, size.1);
        window.key(Key::Tab);
        assert_eq!(focused_name(&window).as_deref(), Some("Collapse"));
        window.leave();
        window.advance(Duration::from_millis(400));
        assert!(!window.app.expanded);
        assert_eq!(focused_name(&window), None);
        window.key(Key::Enter);
        assert!(window.app.playing && !window.app.expanded);
    }

    #[test]
    fn keyboard_focus_follows_expand_and_collapse() {
        let mut window = Harness::with(
            Setup::new().size(COMPACT_SIZE.0, COMPACT_SIZE.1),
            Island::default(),
        );
        window.key(Key::Tab); // Play/Pause
        window.key(Key::Tab); // Expand
        assert_eq!(focused_name(&window).as_deref(), Some("Expand"));

        window.key(Key::Enter);
        assert!(window.app.expanded && window.app.locked);
        assert_eq!(focused_name(&window).as_deref(), Some("Collapse"));

        window.key(Key::Enter); // Immediately collapse without pressing Tab again.
        assert!(!window.app.expanded);
        assert_eq!(focused_name(&window).as_deref(), Some("Expand"));

        // Clicking in the non-activating-at-start window still enables keyboard use.
        window.click(Role::Button, "Pause");
        assert!(!window.app.playing);
        window.key(Key::Tab);
        assert_eq!(focused_name(&window).as_deref(), Some("Expand"));
        window.key(Key::Enter);
        assert!(window.app.expanded);
    }

    #[test]
    fn fit_scale_handles_small_ultrawide_and_tall_work_areas() {
        let expanded_225 = island_size(true, 2.25);
        assert_eq!(
            fit_scale(expanded_225, Some(Rect::new(0.0, 25.0, 1920.0, 1015.0))),
            1.0
        );
        assert_eq!(fit_scale(expanded_225, None), 1.0);

        // 640x480 work area at 225% text scale: width is the limiting axis.
        let small = Rect::new(0.0, 0.0, 640.0, 480.0);
        let small_fit = fit_scale(expanded_225, Some(small));
        assert!(small_fit < 1.0);
        let small_window = scaled_window_size(expanded_225, small_fit);
        assert!(small_window.0 <= small.w + 0.01);
        assert!(TOP_MARGIN + small_window.1 <= small.h);
        assert!((small_window.0 - 640.0).abs() < 0.01);

        // Compact at 225% is 720 wide and also exceeds 640 without fit.
        let compact_225 = island_size(false, 2.25);
        let compact_fit = fit_scale(compact_225, Some(small));
        assert!(compact_fit < 1.0);
        let compact_window = scaled_window_size(compact_225, compact_fit);
        assert!(compact_window.0 <= small.w + 0.01);
        assert!(TOP_MARGIN + compact_window.1 <= small.h);

        // Ultrawide but short (remote desktop / small VM): height constrains fit.
        let short_wide = Rect::new(-1920.0, 25.0, 3440.0, 260.0);
        let short_fit = fit_scale(expanded_225, Some(short_wide));
        assert!((short_fit - (260.0 - TOP_MARGIN) / expanded_225.1).abs() < 1e-5);
        let short_window = scaled_window_size(expanded_225, short_fit);
        assert!(short_window.0 <= short_wide.w && short_fit < 1.0);
        assert!(TOP_MARGIN + short_window.1 <= short_wide.h + 0.01);
        let (x, y) = top_center(short_wide, short_window.0);
        assert!(x >= short_wide.x && x + short_window.0 <= short_wide.right() + 0.01);
        assert_eq!(y, short_wide.y + TOP_MARGIN);
        assert!(y + short_window.1 <= short_wide.bottom() + 0.01);

        // Very narrow but tall: width constrains fit.
        let narrow_tall = Rect::new(0.0, 0.0, 300.0, 2000.0);
        let narrow_fit = fit_scale(expanded_225, Some(narrow_tall));
        assert!((narrow_fit - 300.0 / expanded_225.0).abs() < 1e-5);
        let narrow_window = scaled_window_size(expanded_225, narrow_fit);
        assert!((narrow_window.0 - 300.0).abs() < 0.01);
        assert!(TOP_MARGIN + narrow_window.1 <= narrow_tall.h);
    }

    struct WorkAreaIsland {
        island: Island,
        work_area: Rect,
    }

    impl App for WorkAreaIsland {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.island.frame(ui, Some(self.work_area));
        }
    }

    #[test]
    fn small_work_area_scales_subtree_and_keeps_controls_reachable() {
        let area = Rect::new(0.0, 25.0, 640.0, 480.0);
        let app = WorkAreaIsland {
            island: Island::default(),
            work_area: area,
        };
        let mut window = Harness::with(Setup::new().size(640, 480), app);
        window.ctx.set_system_text_scale(2.25);
        let compact_out = window.frame();
        let compact_size = compact_out.window_size.expect("compact resize");
        window.resize(compact_size.0, compact_size.1);

        let compact_rects: Vec<Rect> = window
            .all(Role::Button)
            .iter()
            .map(|b| b.rect())
            .chain([
                window.get(Role::Label, "Midnight City").rect(),
                window.get(Role::Label, "Now playing").rect(),
            ])
            .collect();
        assert_rects_inside_and_disjoint("scaled compact", compact_size, &compact_rects);

        // Hit-testing inside the scaled subtree must still hit the intended buttons.
        window.click(Role::Button, "Pause");
        assert!(!window.app.island.playing);
        let expanded_out = window.click(Role::Button, "Expand");
        let expanded_size = expanded_out.window_size.expect("expanded resize");
        assert!(expanded_size.0 <= area.w + 0.01);
        assert!(TOP_MARGIN + expanded_size.1 <= area.h);
        window.resize(expanded_size.0, expanded_size.1);

        let expanded_rects: Vec<Rect> = window
            .all(Role::Button)
            .iter()
            .map(|b| b.rect())
            .chain([
                window.get(Role::Label, "Now playing").rect(),
                window.get(Role::Label, "Midnight City").rect(),
                window.get(Role::Label, "M83").rect(),
                window.get(Role::Label, "Paused").rect(),
                window
                    .get(Role::Label, "Demo activity · local state only")
                    .rect(),
            ])
            .collect();
        assert_rects_inside_and_disjoint("scaled expanded", expanded_size, &expanded_rects);
        for rect in &expanded_rects {
            assert!(rect.x >= 0.0 && rect.right() <= expanded_size.0 + 0.01);
        }

        window.click(Role::Button, "Play");
        assert!(window.app.island.playing);
        let collapsed_out = window.click(Role::Button, "Collapse");
        assert!(!window.app.island.expanded && !window.app.island.locked);
        let collapsed_size = collapsed_out.window_size.unwrap();
        window.resize(collapsed_size.0, collapsed_size.1);

        // Steady state issues no further size or position requests.
        let idle = window.frame();
        assert_eq!(idle.window_size, None);
        assert_eq!(idle.window_position, None);
    }

    #[test]
    fn controls_and_labels_stay_inside_window_at_supported_text_scales() {
        for scale in [1.0, 1.5, 2.0, 2.25] {
            let mut window = Harness::with(
                Setup::new().size(COMPACT_SIZE.0, COMPACT_SIZE.1),
                Island::default(),
            );
            window.ctx.set_system_text_scale(scale);
            window.frame();
            let compact_out = window.output().window_size;
            let compact_size = compact_out.unwrap_or_else(|| island_size(false, scale));
            assert_eq!(compact_size, island_size(false, scale));
            window.resize(compact_size.0, compact_size.1);

            let mut compact_rects: Vec<Rect> =
                window.all(Role::Button).iter().map(|b| b.rect()).collect();
            assert_eq!(compact_rects.len(), 2);
            for label in ["Midnight City", "Now playing"] {
                let label_rect = window.get(Role::Label, label).rect();
                compact_rects.push(label_rect);
            }
            assert_rects_inside_and_disjoint(
                &format!("compact scale {scale}"),
                compact_size,
                &compact_rects,
            );

            // Expand through the real button, then resize to the output size.
            let expanded_out = window.click(Role::Button, "Expand");
            let expanded_size = expanded_out
                .window_size
                .expect("expanded size request follows text scale");
            assert_eq!(expanded_size, island_size(true, scale));
            window.resize(expanded_size.0, expanded_size.1);

            let buttons = window.all(Role::Button);
            assert_eq!(buttons.len(), 3);
            let mut expanded_rects: Vec<Rect> = buttons.iter().map(|b| b.rect()).collect();
            for label in [
                "Now playing",
                "Midnight City",
                "M83",
                "Playing",
                "Demo activity · local state only",
            ] {
                let label_rect = window.get(Role::Label, label).rect();
                expanded_rects.push(label_rect);
            }
            assert_rects_inside_and_disjoint(
                &format!("expanded scale {scale}"),
                expanded_size,
                &expanded_rects,
            );

            // Also verify paused labels fit (label text changes from Playing to Paused).
            window.click(Role::Button, "Pause");
            let paused_rects: Vec<Rect> = [
                window.get(Role::Label, "Paused").rect(),
                window.get(Role::Button, "Play").rect(),
            ]
            .to_vec();
            assert_rects_inside_and_disjoint(
                &format!("paused scale {scale}"),
                expanded_size,
                &paused_rects,
            );

            let idle = window.frame();
            assert_eq!(idle.window_size, None);
            assert_eq!(idle.window_position, None);
            assert!(!idle.repaint);
        }
    }
}
