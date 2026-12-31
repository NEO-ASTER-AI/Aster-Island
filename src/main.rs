#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod media;

use std::time::Duration;

use cpui::{App, Appearance, Color, IconName as I, Key, Options, Rect, Ui};
use media::{MediaBridge, MediaIssue, MediaPhase};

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
    hovered: bool,
    hover_started: Option<Duration>,
    left_at: Option<Duration>,
    pending_focus: Option<FocusTarget>,
    applied_size: Option<(f32, f32)>,
    applied_work_area: Option<AreaKey>,
    media: MediaBridge,
}

impl Default for Island {
    fn default() -> Self {
        Self::with_media(MediaBridge::default())
    }
}

impl Island {
    fn with_media(media: MediaBridge) -> Self {
        Self {
            expanded: false,
            locked: false,
            hovered: false,
            hover_started: None,
            left_at: None,
            pending_focus: None,
            applied_size: None,
            applied_work_area: None,
            media,
        }
    }

    fn with_media_factory(factory: media::SourceFactory) -> Self {
        Self::with_media(MediaBridge::with_factory(factory))
    }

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
        self.media.poll();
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

    fn is_playing(&self) -> bool {
        self.media.track().is_some_and(|track| track.playing)
    }

    fn can_control_playback(&self) -> bool {
        self.media.phase() == MediaPhase::Connected
            && self.media.track().is_some()
            && !matches!(
                self.media.issue(),
                Some(
                    MediaIssue::PermissionDenied
                        | MediaIssue::Unavailable
                        | MediaIssue::WorkerStopped
                )
            )
    }

    fn shows_connect(&self) -> bool {
        matches!(
            self.media.phase(),
            MediaPhase::Disconnected | MediaPhase::Stopped
        )
    }

    fn can_retry(&self) -> bool {
        self.media.phase() == MediaPhase::Connected
            && matches!(
                self.media.issue(),
                Some(
                    MediaIssue::PermissionDenied
                        | MediaIssue::PartialPermissionDenied
                        | MediaIssue::Unavailable
                        | MediaIssue::CommandFailed
                )
            )
    }

    fn empty_state_title(&self) -> &'static str {
        if self.media.issue() == Some(MediaIssue::PermissionDenied) {
            return "Permission needed";
        }
        match self.media.phase() {
            MediaPhase::Disconnected => "Not connected",
            MediaPhase::Connecting => "Connecting…",
            MediaPhase::Stopped => "Media stopped",
            MediaPhase::Connected => match self.media.issue() {
                Some(MediaIssue::Unavailable) => "Media unavailable",
                Some(MediaIssue::CommandFailed) => "Command failed",
                _ => "No session",
            },
        }
    }

    fn display_title(&self) -> &str {
        if self.media.issue() == Some(MediaIssue::PermissionDenied) {
            return "Permission needed";
        }
        if let Some(track) = self.media.track() {
            if track.title.is_empty() {
                "Untitled"
            } else {
                &track.title
            }
        } else {
            self.empty_state_title()
        }
    }

    fn compact_status(&self) -> &str {
        match self.media.phase() {
            MediaPhase::Disconnected => "Connect media",
            MediaPhase::Connecting => "Connecting…",
            MediaPhase::Stopped => "Worker stopped",
            MediaPhase::Connected => match self.media.issue() {
                Some(MediaIssue::PermissionDenied) => "Automation needed",
                Some(MediaIssue::Unavailable) => "Unavailable",
                Some(MediaIssue::CommandFailed) if self.media.track().is_none() => {
                    "Playback command rejected"
                }
                _ => {
                    if let Some(track) = self.media.track() {
                        if track.playing {
                            "Now playing"
                        } else {
                            "Paused"
                        }
                    } else {
                        "No active session"
                    }
                }
            },
        }
    }

    fn expanded_secondary_text(&self) -> String {
        if let Some(track) = self.media.track() {
            if track.artist.is_empty() {
                "Unknown artist".to_owned()
            } else {
                track.artist.clone()
            }
        } else {
            self.compact_status().to_owned()
        }
    }

    fn playback_state_label(&self) -> Option<&'static str> {
        self.media
            .track()
            .map(|track| if track.playing { "Playing" } else { "Paused" })
    }

    fn footer_status(&self) -> String {
        if matches!(
            self.media.issue(),
            Some(MediaIssue::PermissionDenied | MediaIssue::PartialPermissionDenied)
        ) {
            return "Automation permission needed".to_owned();
        }
        match self.media.phase() {
            MediaPhase::Disconnected => "Media disconnected".to_owned(),
            MediaPhase::Connecting => "Connecting to media".to_owned(),
            MediaPhase::Stopped => "Media worker stopped".to_owned(),
            MediaPhase::Connected => match self.media.issue() {
                Some(MediaIssue::CommandFailed) => "Playback command failed".to_owned(),
                Some(MediaIssue::Unavailable) => "Media temporarily unavailable".to_owned(),
                Some(MediaIssue::WorkerStopped) => "Media worker stopped".to_owned(),
                Some(MediaIssue::PermissionDenied | MediaIssue::PartialPermissionDenied) => {
                    "Automation permission needed".to_owned()
                }
                None => match self.media.track() {
                    Some(track) => format!("Connected · {}", track.source_label),
                    None => "No active media session".to_owned(),
                },
            },
        }
    }

    fn action_button(&mut self, ui: &mut Ui<'_>, compact: bool) {
        if self.shows_connect() {
            if compact {
                if ui.button("Connect").small().ghost().clicked() {
                    let waker = ui.waker();
                    self.media.connect(waker);
                }
            } else if ui.button("Connect").primary().w_fill().clicked() {
                let waker = ui.waker();
                self.media.connect(waker);
            }
            return;
        }

        let playing = self.is_playing();
        let label = if playing { "Pause" } else { "Play" };
        let disabled = !self.can_control_playback();
        let clicked = if compact {
            ui.button(label)
                .small()
                .ghost()
                .disabled(disabled)
                .clicked()
        } else {
            let icon = if playing { I::Pause } else { I::Play };
            ui.button(label)
                .icon(icon)
                .primary()
                .w_fill()
                .disabled(disabled)
                .clicked()
        };
        if clicked {
            self.media.set_playing(!playing);
        }
    }

    fn compact_view(&mut self, ui: &mut Ui<'_>) {
        const TEXT_WIDTH: f32 = 96.0;
        ui.row().fill().gap(8).items_center().children(|ui| {
            artwork(ui, 34.0);
            ui.column().w(TEXT_WIDTH).gap(1).children(|ui| {
                ui.text(self.display_title())
                    .text_sm()
                    .font_semibold()
                    .truncate()
                    .w(TEXT_WIDTH);
                ui.text(self.compact_status())
                    .text_sm()
                    .muted()
                    .truncate()
                    .w(TEXT_WIDTH);
            });
            ui.spacer();
            self.action_button(ui, true);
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
        const TEXT_WIDTH: f32 = 250.0;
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
        ui.row().w_fill().gap(14).items_center().children(|ui| {
            artwork(ui, 64.0);
            ui.column().w(TEXT_WIDTH).gap(4).children(|ui| {
                ui.text(self.display_title())
                    .font_semibold()
                    .truncate()
                    .w(TEXT_WIDTH);
                ui.text(self.expanded_secondary_text())
                    .text_sm()
                    .muted()
                    .truncate()
                    .w(TEXT_WIDTH);
                if let Some(state_label) = self.playback_state_label() {
                    ui.text(state_label)
                        .text_sm()
                        .text_color(Color::hex(ACCENT))
                        .truncate()
                        .w(TEXT_WIDTH);
                }
            });
        });
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.text(self.footer_status())
                .text_sm()
                .muted()
                .truncate()
                .w_fill();
            if self.can_retry() && ui.button("Retry").small().ghost().clicked() {
                self.media.retry();
            }
        });
        ui.row().w_fill().gap(8).children(|ui| {
            self.action_button(ui, false);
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

    fn update(&mut self, app: &mut cpui::AppControl<'_>) {
        self.media.poll();
        if app.windows().is_empty() {
            app.quit();
        }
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
    cpui::run(
        options(),
        Island::with_media_factory(media::platform_factory()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui_test::{Harness, Role, Setup};
    use media::{MediaCommand, MediaSnapshot, SourceFactory, TrackInfo, WorkerLauncher};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{Receiver, Sender};

    const FIXTURE_APP_ID: &str = "com.fixture.player";

    struct FakePeer {
        cmd_rx: Option<Receiver<MediaCommand>>,
        snap_tx: Option<Sender<MediaSnapshot>>,
    }

    impl FakePeer {
        fn emit(&self, track: Option<TrackInfo>, issue: Option<MediaIssue>) {
            self.snap_tx
                .as_ref()
                .expect("fake event sender alive")
                .send(MediaSnapshot { track, issue })
                .expect("island event receiver alive");
        }

        fn commands(&self) -> Vec<MediaCommand> {
            self.cmd_rx
                .as_ref()
                .expect("fake command receiver alive")
                .try_iter()
                .collect()
        }
    }

    type PeerSlots = Arc<std::sync::Mutex<Vec<FakePeer>>>;

    fn capturing_media_bridge() -> (MediaBridge, PeerSlots, Arc<AtomicUsize>) {
        let slots: PeerSlots = Arc::new(std::sync::Mutex::new(Vec::new()));
        let launcher_slots = slots.clone();
        let launches = Arc::new(AtomicUsize::new(0));
        let launcher_count = launches.clone();
        let launcher: WorkerLauncher = Arc::new(
            move |_factory: SourceFactory, cmd_rx, evt_tx, _waker: cpui::Waker| {
                launcher_count.fetch_add(1, Ordering::SeqCst);
                launcher_slots
                    .lock()
                    .expect("peer slots lock")
                    .push(FakePeer {
                        cmd_rx: Some(cmd_rx),
                        snap_tx: Some(evt_tx),
                    });
                true
            },
        );
        (MediaBridge::with_test_launcher(launcher), slots, launches)
    }

    fn next_peer(slots: &PeerSlots) -> FakePeer {
        slots.lock().expect("peer slots lock").remove(0)
    }

    fn sample_track(title: &str, artist: &str, playing: bool) -> TrackInfo {
        TrackInfo {
            app_id: FIXTURE_APP_ID.to_owned(),
            title: title.to_owned(),
            artist: artist.to_owned(),
            playing,
            source_label: "Fixture".to_owned(),
        }
    }

    fn fixture_island(track: TrackInfo) -> (Island, FakePeer) {
        let (bridge, slots, launches) = capturing_media_bridge();
        let mut island = Island::with_media(bridge);
        island.media.connect(cpui::Waker::new(|| {}));
        assert_eq!(launches.load(Ordering::SeqCst), 1);
        let peer = next_peer(&slots);
        peer.emit(Some(track), None);
        (island, peer)
    }

    fn connected_harness(track: TrackInfo) -> (Harness<Island>, FakePeer) {
        let (island, peer) = fixture_island(track);
        let mut window = Harness::with(Setup::new().size(COMPACT_SIZE.0, COMPACT_SIZE.1), island);
        window.frame();
        assert_eq!(window.app.media.phase(), MediaPhase::Connected);
        (window, peer)
    }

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

        let first = plan_window_sync(size, None, None, None);
        assert_eq!(first.set_size, Some(size));
        assert_eq!(first.set_position, None);
        assert_eq!(first.applied_size, Some(size));
        assert_eq!(first.applied_work_area, None);

        let retry = plan_window_sync(
            size,
            Some(area_a),
            first.applied_size,
            first.applied_work_area,
        );
        assert_eq!(retry.set_size, None);
        assert_eq!(retry.set_position, Some((800.0, 12.0)));

        let idle = plan_window_sync(
            size,
            Some(area_a),
            retry.applied_size,
            retry.applied_work_area,
        );
        assert_eq!(idle.set_size, None);
        assert_eq!(idle.set_position, None);

        let area_b = Rect::new(0.0, 48.0, 1920.0, 992.0);
        let moved_work_area = plan_window_sync(
            size,
            Some(area_b),
            idle.applied_size,
            idle.applied_work_area,
        );
        assert_eq!(moved_work_area.set_size, None);
        assert_eq!(moved_work_area.set_position, Some((800.0, 60.0)));

        let area_c = Rect::new(1920.0, 0.0, 1920.0, 1040.0);
        let moved_monitor = plan_window_sync(
            size,
            Some(area_c),
            idle.applied_size,
            idle.applied_work_area,
        );
        assert_eq!(moved_monitor.set_size, None);
        assert_eq!(moved_monitor.set_position, Some((2720.0, 12.0)));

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

        let collapsed = plan_window_sync(
            size,
            Some(area_c),
            settled.applied_size,
            settled.applied_work_area,
        );
        assert_eq!(collapsed.set_size, Some(size));
        assert_eq!(collapsed.set_position, Some((2720.0, 12.0)));
        assert_eq!(collapsed.applied_size, Some(size));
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
    fn expand_collapse_and_quit_work() {
        let mut window = Harness::with(
            Setup::new().size(COMPACT_SIZE.0, COMPACT_SIZE.1),
            Island::default(),
        );
        assert_eq!(window.output().window_size, Some(COMPACT_SIZE));
        assert_eq!(window.app.media.phase(), MediaPhase::Disconnected);
        assert_eq!(
            window.all(Role::Button)[0].name(),
            Some("Connect"),
            "Disconnected compact view leads with Connect"
        );
        assert!(window.find(Role::Button, "Play").is_none());
        assert!(window.find(Role::Button, "Pause").is_none());

        let output = window.click(Role::Button, "Expand");
        assert_eq!(output.window_size, Some(island_size(true, 1.0)));
        assert!(window.app.expanded);
        assert!(window.app.locked);
        assert_eq!(focused_name(&window).as_deref(), Some("Collapse"));
        assert!(window.find(Role::Button, "Connect").is_some());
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

    #[test]
    fn play_pause_sends_commands_and_applies_snapshots_without_optimistic_flip() {
        let track = sample_track("Fixture Track", "Fixture Artist", true);
        let (mut window, peer) = connected_harness(track);

        window.click(Role::Button, "Pause");
        assert!(
            window.app.is_playing(),
            "UI must not optimistically flip state"
        );
        assert!(window.find(Role::Button, "Pause").is_some());
        let commands = peer.commands();
        assert!(
            matches!(
                commands.as_slice(),
                [MediaCommand::SetPlaying { app_id, playing: false }] if app_id == FIXTURE_APP_ID
            ),
            "expected one bound pause command, got {commands:?}"
        );

        peer.emit(
            Some(sample_track("Fixture Track", "Fixture Artist", false)),
            None,
        );
        window.frame();
        assert!(!window.app.is_playing());
        assert!(window.find(Role::Button, "Play").is_some());

        window.click(Role::Button, "Play");
        assert!(!window.app.is_playing());
        assert_eq!(peer.commands().len(), 1);
        peer.emit(
            Some(sample_track("Fixture Track", "Fixture Artist", true)),
            None,
        );
        window.frame();
        assert!(window.app.is_playing());
        assert!(window.find(Role::Button, "Pause").is_some());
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

        window.move_to((20.0, 30.0));
        window.advance(Duration::from_millis(200));
        window.leave();
        window.advance(Duration::from_millis(600));
        assert!(!window.app.expanded);

        window.move_to((20.0, 30.0));
        window.advance(Duration::from_millis(299));
        assert!(!window.app.expanded);
        window.advance(Duration::from_millis(1));
        assert!(window.app.expanded);
        assert!(!window.app.locked);
        assert!(window.find(Role::Button, "Collapse").is_some());

        let settled = window.frame();
        assert!(!settled.repaint);
        assert_eq!(settled.wake, None);

        let size = window.app.size(1.0);
        window.resize(size.0, size.1);
        window.leave();
        window.advance(Duration::from_millis(399));
        assert!(window.app.expanded);
        window.advance(Duration::from_millis(1));
        assert!(!window.app.expanded);
        assert!(window.find(Role::Button, "Expand").is_some());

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
        let track = sample_track("Fixture Track", "Fixture Artist", true);
        let (mut window, peer) = connected_harness(track);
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

        window.click(Role::Button, "Pause");
        assert_eq!(peer.commands().len(), 1);
        assert!(window.app.is_playing(), "pause waits for a worker snapshot");
        assert!(window.app.expanded && window.app.locked);
        peer.emit(
            Some(sample_track("Fixture Track", "Fixture Artist", false)),
            None,
        );
        window.frame();
        assert!(!window.app.is_playing());
        window.leave();
        window.advance(Duration::from_millis(600));
        assert!(window.app.expanded && window.app.locked);

        window.key(Key::Escape);
        assert!(!window.app.expanded);
        assert!(!window.app.locked);
        assert_eq!(focused_name(&window).as_deref(), Some("Expand"));

        let output = window.click(Role::Button, "Expand");
        window.resize(output.window_size.unwrap().0, output.window_size.unwrap().1);
        window.click(Role::Button, "Collapse");
        assert!(!window.app.expanded && !window.app.locked);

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
        let playing_track = sample_track("Fixture Track", "Fixture Artist", true);
        let (mut window, peer) = connected_harness(playing_track.clone());
        window.key(Key::Tab);
        assert_eq!(focused_name(&window).as_deref(), Some("Pause"));
        window.move_to((20.0, 30.0));
        window.advance(Duration::from_millis(300));
        assert!(window.app.expanded && !window.app.locked);
        assert_eq!(focused_name(&window), None);
        let size = island_size(true, 1.0);
        window.resize(size.0, size.1);

        window.leave();
        window.advance(Duration::from_millis(400));
        assert!(!window.app.expanded);
        assert_eq!(focused_name(&window).as_deref(), Some("Pause"));
        window.key(Key::Enter);
        assert!(!window.app.expanded && window.app.is_playing());
        assert_eq!(peer.commands().len(), 1);
        peer.emit(Some(playing_track), None);
        window.frame();
        assert!(window.app.is_playing());
        assert_eq!(focused_name(&window).as_deref(), Some("Pause"));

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
        assert!(window.app.is_playing() && !window.app.expanded);
        assert!(peer.commands().is_empty());
    }

    #[test]
    fn keyboard_focus_follows_expand_and_collapse() {
        let track = sample_track("Fixture Track", "Fixture Artist", true);
        let (mut window, peer) = connected_harness(track);
        window.key(Key::Tab); // Play/Pause
        window.key(Key::Tab); // Expand
        assert_eq!(focused_name(&window).as_deref(), Some("Expand"));

        window.key(Key::Enter);
        assert!(window.app.expanded && window.app.locked);
        assert_eq!(focused_name(&window).as_deref(), Some("Collapse"));

        window.key(Key::Enter);
        assert!(!window.app.expanded);
        assert_eq!(focused_name(&window).as_deref(), Some("Expand"));

        window.click(Role::Button, "Pause");
        assert_eq!(peer.commands().len(), 1);
        assert!(window.app.is_playing());
        peer.emit(
            Some(sample_track("Fixture Track", "Fixture Artist", false)),
            None,
        );
        window.frame();
        assert!(!window.app.is_playing());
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

        let small = Rect::new(0.0, 0.0, 640.0, 480.0);
        let small_fit = fit_scale(expanded_225, Some(small));
        assert!(small_fit < 1.0);
        let small_window = scaled_window_size(expanded_225, small_fit);
        assert!(small_window.0 <= small.w + 0.01);
        assert!(TOP_MARGIN + small_window.1 <= small.h);
        assert!((small_window.0 - 640.0).abs() < 0.01);

        let compact_225 = island_size(false, 2.25);
        let compact_fit = fit_scale(compact_225, Some(small));
        assert!(compact_fit < 1.0);
        let compact_window = scaled_window_size(compact_225, compact_fit);
        assert!(compact_window.0 <= small.w + 0.01);
        assert!(TOP_MARGIN + compact_window.1 <= small.h);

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
        let (island, peer) = fixture_island(sample_track("Fixture Track", "Fixture Artist", true));
        let app = WorkAreaIsland {
            island,
            work_area: area,
        };
        let mut window = Harness::with(Setup::new().size(640, 480), app);
        window.ctx.set_system_text_scale(2.25);
        let first = window.frame();
        let compact_size = first
            .window_size
            .unwrap_or_else(|| window.app.island.size(2.25));
        window.resize(compact_size.0, compact_size.1);

        let compact_rects: Vec<Rect> = window
            .all(Role::Button)
            .iter()
            .map(|b| b.rect())
            .chain([
                window.get(Role::Label, "Fixture Track").rect(),
                window.get(Role::Label, "Now playing").rect(),
            ])
            .collect();
        assert_rects_inside_and_disjoint("scaled compact", compact_size, &compact_rects);

        window.click(Role::Button, "Pause");
        assert!(window.app.island.is_playing());
        peer.emit(
            Some(sample_track("Fixture Track", "Fixture Artist", false)),
            None,
        );
        window.frame();
        assert!(!window.app.island.is_playing());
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
                window.get(Role::Label, "Fixture Track").rect(),
                window.get(Role::Label, "Fixture Artist").rect(),
                window.get(Role::Label, "Paused").rect(),
                window.get(Role::Label, "Connected · Fixture").rect(),
            ])
            .collect();
        assert_rects_inside_and_disjoint("scaled expanded", expanded_size, &expanded_rects);
        for rect in &expanded_rects {
            assert!(rect.x >= 0.0 && rect.right() <= expanded_size.0 + 0.01);
        }

        window.click(Role::Button, "Play");
        peer.emit(
            Some(sample_track("Fixture Track", "Fixture Artist", true)),
            None,
        );
        window.frame();
        assert!(window.app.island.is_playing());
        let collapsed_out = window.click(Role::Button, "Collapse");
        assert!(!window.app.island.expanded && !window.app.island.locked);
        let collapsed_size = collapsed_out.window_size.unwrap();
        window.resize(collapsed_size.0, collapsed_size.1);

        let idle = window.frame();
        assert_eq!(idle.window_size, None);
        assert_eq!(idle.window_position, None);
    }

    #[test]
    fn controls_and_labels_stay_inside_window_at_supported_text_scales() {
        for scale in [1.0, 1.5, 2.0, 2.25] {
            let track = sample_track("Fixture Track", "Fixture Artist", true);
            let (mut window, peer) = connected_harness(track);
            window.ctx.set_system_text_scale(scale);
            window.frame();
            let compact_size = window
                .output()
                .window_size
                .unwrap_or_else(|| island_size(false, scale));
            assert_eq!(compact_size, island_size(false, scale));
            window.resize(compact_size.0, compact_size.1);

            let mut compact_rects: Vec<Rect> =
                window.all(Role::Button).iter().map(|b| b.rect()).collect();
            assert_eq!(compact_rects.len(), 2);
            for label in ["Fixture Track", "Now playing"] {
                compact_rects.push(window.get(Role::Label, label).rect());
            }
            assert_rects_inside_and_disjoint(
                &format!("compact scale {scale}"),
                compact_size,
                &compact_rects,
            );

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
                "Fixture Track",
                "Fixture Artist",
                "Playing",
                "Connected · Fixture",
            ] {
                expanded_rects.push(window.get(Role::Label, label).rect());
            }
            assert_rects_inside_and_disjoint(
                &format!("expanded scale {scale}"),
                expanded_size,
                &expanded_rects,
            );

            window.click(Role::Button, "Pause");
            assert!(window.app.is_playing());
            peer.emit(
                Some(sample_track("Fixture Track", "Fixture Artist", false)),
                None,
            );
            window.frame();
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

    #[test]
    fn connect_is_explicit_idempotent_and_preserves_control_ids() {
        let (bridge, slots, launches) = capturing_media_bridge();
        let island = Island::with_media(bridge);
        let mut window = Harness::with(Setup::new().size(COMPACT_SIZE.0, COMPACT_SIZE.1), island);
        for _ in 0..4 {
            window.frame();
        }
        assert_eq!(launches.load(Ordering::SeqCst), 0);

        window.move_to((20.0, 30.0));
        window.advance(Duration::from_millis(300));
        assert!(window.app.expanded && !window.app.locked);
        let expanded_size = island_size(true, 1.0);
        window.resize(expanded_size.0, expanded_size.1);
        assert_eq!(launches.load(Ordering::SeqCst), 0);

        let collapse_id = window.get(Role::Button, "Collapse").id;
        let connect_id = window.get(Role::Button, "Connect").id;
        let quit_id = window.get(Role::Button, "Quit").id;

        window.click(Role::Button, "Connect");
        assert_eq!(launches.load(Ordering::SeqCst), 1);
        assert_eq!(window.app.media.phase(), MediaPhase::Connecting);
        let _first_peer = next_peer(&slots);

        window.frame();
        assert_eq!(launches.load(Ordering::SeqCst), 1);
        let play = window.get(Role::Button, "Play");
        assert!(play.node.is_disabled(), "Play is disabled while connecting");
        assert_eq!(play.id, connect_id, "Play occupies the Connect slot ID");
        assert_eq!(window.get(Role::Button, "Collapse").id, collapse_id);
        assert_eq!(window.get(Role::Button, "Quit").id, quit_id);
        window.click(Role::Button, "Play");
        assert_eq!(launches.load(Ordering::SeqCst), 1);

        let waker = cpui::Waker::new(|| {});
        window.app.media.connect(waker.clone());
        window.app.media.connect(waker);
        assert_eq!(launches.load(Ordering::SeqCst), 1);
        assert_eq!(window.app.media.phase(), MediaPhase::Connecting);
    }

    #[test]
    fn no_session_clears_old_track_disables_play_and_recovers_without_respawn() {
        let original = sample_track("Old Track", "Old Artist", true);
        let (mut window, peer) = connected_harness(original.clone());
        window.click(Role::Button, "Expand");
        window.resize(EXPANDED_SIZE.0, EXPANDED_SIZE.1);

        peer.emit(None, None);
        window.frame();
        assert_eq!(window.app.media.phase(), MediaPhase::Connected);
        assert!(window.app.media.track().is_none());
        assert!(window.find(Role::Label, "Old Track").is_none());
        assert!(window.find(Role::Label, "No session").is_some());
        let play = window.get(Role::Button, "Play");
        assert!(play.node.is_disabled());
        window.click(Role::Button, "Play");
        assert!(peer.commands().is_empty());

        let recovered = sample_track("Recovered Track", "Recovered Artist", true);
        peer.emit(Some(recovered.clone()), None);
        window.frame();
        assert!(window.find(Role::Label, "Recovered Track").is_some());
        window.click(Role::Button, "Pause");
        assert_eq!(peer.commands().len(), 1);
    }

    #[test]
    fn permission_and_unavailable_issues_offer_retry_and_never_expose_stderr() {
        let track = sample_track("Private Real Title", "Real Artist", true);
        let (mut window, peer) = connected_harness(track.clone());
        window.click(Role::Button, "Expand");
        window.resize(EXPANDED_SIZE.0, EXPANDED_SIZE.1);
        let collapse_id = window.get(Role::Button, "Collapse").id;
        let quit_id = window.get(Role::Button, "Quit").id;

        peer.emit(None, Some(MediaIssue::PermissionDenied));
        window.frame();
        assert!(window.find(Role::Label, "Permission needed").is_some());
        assert!(
            window
                .find(Role::Label, "Automation permission needed")
                .is_some()
        );
        assert!(window.find(Role::Label, "Private Real Title").is_none());
        let play = window.get(Role::Button, "Play");
        assert!(play.node.is_disabled());
        window.click(Role::Button, "Play");
        assert!(peer.commands().is_empty());

        window.click(Role::Button, "Retry");
        assert!(matches!(
            peer.commands().as_slice(),
            [MediaCommand::Refresh]
        ));
        assert_eq!(window.app.media.issue(), Some(MediaIssue::PermissionDenied));
        assert_eq!(window.get(Role::Button, "Collapse").id, collapse_id);
        assert_eq!(window.get(Role::Button, "Quit").id, quit_id);

        peer.emit(None, Some(MediaIssue::Unavailable));
        window.frame();
        assert!(
            window
                .find(Role::Label, "Media temporarily unavailable")
                .is_some()
        );
        assert!(window.get(Role::Button, "Play").node.is_disabled());
        assert!(window.find(Role::Button, "Retry").is_some());
        assert!(window.find(Role::Label, "(-1743)").is_none());

        peer.emit(Some(track), None);
        window.frame();
        assert!(window.find(Role::Button, "Retry").is_none());
        assert!(!window.get(Role::Button, "Pause").node.is_disabled());
        assert_eq!(window.get(Role::Button, "Collapse").id, collapse_id);
        assert_eq!(window.get(Role::Button, "Quit").id, quit_id);
    }

    #[test]
    fn command_failure_keeps_real_state_lock_and_focus() {
        let track = sample_track("Still Playing", "Real Artist", true);
        let (mut window, peer) = connected_harness(track.clone());
        window.click(Role::Button, "Expand");
        window.resize(EXPANDED_SIZE.0, EXPANDED_SIZE.1);
        let collapse_id = window.get(Role::Button, "Collapse").id;
        let quit_id = window.get(Role::Button, "Quit").id;

        window.click(Role::Button, "Pause");
        assert_eq!(peer.commands().len(), 1);
        peer.emit(Some(track.clone()), Some(MediaIssue::CommandFailed));
        window.frame();

        assert!(window.app.is_playing());
        assert!(!window.get(Role::Button, "Pause").node.is_disabled());
        assert!(
            window
                .find(Role::Label, "Playback command failed")
                .is_some()
        );
        assert!(window.find(Role::Button, "Retry").is_some());
        assert!(window.app.expanded && window.app.locked);
        assert_eq!(focused_name(&window).as_deref(), Some("Pause"));
        assert_eq!(window.get(Role::Button, "Collapse").id, collapse_id);
        assert_eq!(window.get(Role::Button, "Quit").id, quit_id);
    }

    #[test]
    fn channel_disconnect_both_directions_stops_clears_and_reconnects() {
        let (bridge, slots, launches) = capturing_media_bridge();
        let mut window = Harness::with(
            Setup::new().size(COMPACT_SIZE.0, COMPACT_SIZE.1),
            Island::with_media(bridge),
        );
        window.click(Role::Button, "Connect");
        assert_eq!(launches.load(Ordering::SeqCst), 1);
        let mut peer_a = next_peer(&slots);
        let first_track = sample_track("First Session", "Artist A", true);
        peer_a.emit(Some(first_track), None);
        window.frame();
        assert!(window.find(Role::Label, "First Session").is_some());

        window.click(Role::Button, "Expand");
        window.resize(EXPANDED_SIZE.0, EXPANDED_SIZE.1);
        assert!(window.app.expanded && window.app.locked);

        // Worker -> UI direction closes while UI -> worker receiver is still alive.
        peer_a.snap_tx.take();
        window.frame();
        assert_eq!(window.app.media.phase(), MediaPhase::Stopped);
        assert_eq!(window.app.media.issue(), Some(MediaIssue::WorkerStopped));
        assert!(window.app.media.track().is_none());
        assert!(window.find(Role::Label, "First Session").is_none());
        assert!(window.app.expanded && window.app.locked);
        assert!(window.find(Role::Button, "Connect").is_some());

        window.click(Role::Button, "Connect");
        assert_eq!(launches.load(Ordering::SeqCst), 2);
        let mut peer_b = next_peer(&slots);
        let second_track = sample_track("Second Session", "Artist B", true);
        peer_b.emit(Some(second_track), None);
        window.frame();
        assert!(window.find(Role::Label, "Second Session").is_some());

        // UI -> worker command send fails while worker -> UI sender is still open.
        peer_b.cmd_rx.take();
        window.click(Role::Button, "Pause");
        assert_eq!(window.app.media.phase(), MediaPhase::Stopped);
        assert_eq!(window.app.media.issue(), Some(MediaIssue::WorkerStopped));
        assert!(window.app.media.track().is_none());
        assert!(window.find(Role::Label, "Second Session").is_none());
        assert!(window.app.expanded && window.app.locked);

        window.click(Role::Button, "Connect");
        assert_eq!(launches.load(Ordering::SeqCst), 3);
        let peer_c = next_peer(&slots);
        peer_c.emit(Some(sample_track("Third Session", "Artist C", false)), None);
        window.frame();
        assert!(window.find(Role::Label, "Third Session").is_some());
        assert_eq!(window.app.media.phase(), MediaPhase::Connected);
    }

    fn assert_no_nontrack_playback_labels(window: &Harness<Island>) {
        assert!(window.app.media.track().is_none());
        assert_eq!(window.app.playback_state_label(), None);
        for label in ["Paused", "Playing", "Unknown artist"] {
            assert!(
                window.find(Role::Label, label).is_none(),
                "unexpected {label} label without a track"
            );
        }
    }

    #[test]
    fn nontrack_states_use_phase_or_issue_text_without_fake_paused_rows() {
        let (bridge, slots, _) = capturing_media_bridge();
        let mut window = Harness::with(
            Setup::new().size(COMPACT_SIZE.0, COMPACT_SIZE.1),
            Island::with_media(bridge),
        );
        window.click(Role::Button, "Expand");
        window.resize(EXPANDED_SIZE.0, EXPANDED_SIZE.1);
        window.frame();
        assert_no_nontrack_playback_labels(&window);
        assert!(window.find(Role::Label, "Media disconnected").is_some());

        window.click(Role::Button, "Connect");
        window.frame();
        assert_eq!(window.app.media.phase(), MediaPhase::Connecting);
        assert_no_nontrack_playback_labels(&window);
        assert!(window.find(Role::Label, "Connecting to media").is_some());
        let mut peer = next_peer(&slots);

        peer.emit(None, Some(MediaIssue::PermissionDenied));
        window.frame();
        assert_no_nontrack_playback_labels(&window);
        assert!(window.find(Role::Label, "Permission needed").is_some());
        assert!(
            window
                .find(Role::Label, "Automation permission needed")
                .is_some()
        );

        peer.emit(None, Some(MediaIssue::CommandFailed));
        window.frame();
        assert_no_nontrack_playback_labels(&window);
        assert_eq!(window.app.display_title(), "Command failed");
        assert_ne!(window.app.compact_status(), "No active session");
        assert!(
            window
                .find(Role::Label, "Playback command failed")
                .is_some()
        );
        assert!(window.find(Role::Button, "Retry").is_some());
        assert!(window.get(Role::Button, "Play").node.is_disabled());

        window.click(Role::Button, "Collapse");
        window.resize(COMPACT_SIZE.0, COMPACT_SIZE.1);
        assert!(window.find(Role::Label, "Command failed").is_some());
        assert!(window.find(Role::Label, "No active session").is_none());
        window.click(Role::Button, "Expand");
        window.resize(EXPANDED_SIZE.0, EXPANDED_SIZE.1);
        window.click(Role::Button, "Retry");
        assert!(matches!(
            peer.commands().as_slice(),
            [MediaCommand::Refresh]
        ));

        peer.emit(None, Some(MediaIssue::Unavailable));
        window.frame();
        assert_no_nontrack_playback_labels(&window);
        assert!(
            window
                .find(Role::Label, "Media temporarily unavailable")
                .is_some()
        );

        peer.emit(None, None);
        window.frame();
        assert_no_nontrack_playback_labels(&window);
        assert!(window.find(Role::Label, "No session").is_some());
        assert!(
            window
                .find(Role::Label, "No active media session")
                .is_some()
        );

        peer.snap_tx.take();
        window.frame();
        assert_eq!(window.app.media.phase(), MediaPhase::Stopped);
        assert_no_nontrack_playback_labels(&window);
        assert!(window.find(Role::Label, "Media stopped").is_some());
        assert!(window.find(Role::Label, "Media worker stopped").is_some());
    }

    #[test]
    fn partial_permission_keeps_real_track_playback_controls_and_retry() {
        let track = sample_track("Healthy Spotify Track", "Healthy Artist", true);
        let (mut window, peer) = connected_harness(track.clone());
        window.click(Role::Button, "Expand");
        window.resize(EXPANDED_SIZE.0, EXPANDED_SIZE.1);

        peer.emit(Some(track), Some(MediaIssue::PartialPermissionDenied));
        window.frame();
        assert!(window.find(Role::Label, "Healthy Spotify Track").is_some());
        assert!(window.find(Role::Label, "Healthy Artist").is_some());
        assert!(window.find(Role::Label, "Playing").is_some());
        assert_eq!(window.app.compact_status(), "Now playing");
        assert!(window.app.can_control_playback());
        assert!(window.app.can_retry());
        assert!(!window.get(Role::Button, "Pause").node.is_disabled());
        assert!(
            window
                .find(Role::Label, "Automation permission needed")
                .is_some()
        );
        assert!(window.find(Role::Button, "Retry").is_some());

        window.click(Role::Button, "Pause");
        assert!(matches!(
            peer.commands().as_slice(),
            [MediaCommand::SetPlaying { playing: false, .. }]
        ));
        let paused_track = sample_track("Healthy Spotify Track", "Healthy Artist", false);
        peer.emit(
            Some(paused_track),
            Some(MediaIssue::PartialPermissionDenied),
        );
        window.frame();
        assert!(window.find(Role::Label, "Paused").is_some());
        assert_eq!(window.app.compact_status(), "Paused");
        assert!(!window.get(Role::Button, "Play").node.is_disabled());

        window.click(Role::Button, "Retry");
        assert!(matches!(
            peer.commands().as_slice(),
            [MediaCommand::Refresh]
        ));

        window.click(Role::Button, "Collapse");
        window.resize(COMPACT_SIZE.0, COMPACT_SIZE.1);
        assert!(window.find(Role::Label, "Healthy Spotify Track").is_some());
        assert!(window.find(Role::Label, "Paused").is_some());
    }

    #[test]
    fn old_event_sender_after_reconnect_cannot_overwrite_new_ui_track() {
        let (bridge, slots, _) = capturing_media_bridge();
        let mut window = Harness::with(
            Setup::new().size(COMPACT_SIZE.0, COMPACT_SIZE.1),
            Island::with_media(bridge),
        );
        window.click(Role::Button, "Connect");
        let mut old_peer = next_peer(&slots);
        old_peer.emit(Some(sample_track("Old session", "Old artist", true)), None);
        window.frame();
        assert!(window.find(Role::Label, "Old session").is_some());

        // Drop only the command receiver, retaining the old worker's event sender.
        old_peer.cmd_rx.take();
        window.app.media.retry();
        window.frame();
        assert_eq!(window.app.media.phase(), MediaPhase::Stopped);

        window.click(Role::Button, "Connect");
        let new_peer = next_peer(&slots);
        new_peer.emit(Some(sample_track("New session", "New artist", true)), None);
        window.frame();
        assert!(window.find(Role::Label, "New session").is_some());

        let stale_send = old_peer
            .snap_tx
            .as_ref()
            .expect("old sender still held")
            .send(MediaSnapshot {
                track: Some(sample_track("Stale old session", "Old artist", true)),
                issue: None,
            });
        assert!(stale_send.is_err(), "old channel receiver was replaced");
        window.frame();
        assert!(window.find(Role::Label, "Stale old session").is_none());
        assert!(window.find(Role::Label, "New session").is_some());
    }

    #[test]
    fn long_track_metadata_truncates_and_retry_does_not_overlap_controls() {
        let long_title = format!("超长曲名-{}", "VeryLongUnbrokenTitleSegment".repeat(24));
        let long_artist = format!("Artist | {}", "LongArtistNameWithSpaces ".repeat(20));
        for scale in [1.0, 1.5, 2.0, 2.25] {
            let track = TrackInfo {
                title: long_title.clone(),
                artist: long_artist.clone(),
                source_label: "A rather long media source label for geometry verification"
                    .to_owned(),
                ..sample_track("", "", true)
            };
            let (mut window, peer) = connected_harness(track);
            window.ctx.set_system_text_scale(scale);
            window.frame();
            let compact_size = window
                .output()
                .window_size
                .unwrap_or_else(|| island_size(false, scale));
            window.resize(compact_size.0, compact_size.1);

            let mut compact_rects: Vec<Rect> =
                window.all(Role::Button).iter().map(|b| b.rect()).collect();
            let compact_title = window.get(Role::Label, &long_title).rect();
            assert!(compact_title.w <= compact_size.0 * 0.4);
            compact_rects.push(compact_title);
            compact_rects.push(window.get(Role::Label, "Now playing").rect());
            assert_rects_inside_and_disjoint(
                &format!("long compact {scale}"),
                compact_size,
                &compact_rects,
            );

            let expanded_out = window.click(Role::Button, "Expand");
            let expanded_size = expanded_out.window_size.unwrap();
            window.resize(expanded_size.0, expanded_size.1);
            peer.emit(
                Some(TrackInfo {
                    title: long_title.clone(),
                    artist: long_artist.clone(),
                    source_label: "A rather long media source label for geometry verification"
                        .to_owned(),
                    ..sample_track("", "", true)
                }),
                Some(MediaIssue::CommandFailed),
            );
            window.frame();

            let mut rects: Vec<Rect> = window.all(Role::Button).iter().map(|b| b.rect()).collect();
            for label in [
                long_title.as_str(),
                long_artist.as_str(),
                "Playing",
                "Playback command failed",
            ] {
                rects.push(window.get(Role::Label, label).rect());
            }
            let title_rect = window.get(Role::Label, &long_title).rect();
            assert!(title_rect.w <= expanded_size.0 * 0.75);
            assert_rects_inside_and_disjoint(
                &format!("long expanded with Retry {scale}"),
                expanded_size,
                &rects,
            );

            window.click(Role::Button, "Pause");
            assert_eq!(peer.commands().len(), 1);
        }
    }
}
