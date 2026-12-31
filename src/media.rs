use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use cpui::Waker;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

const WORKER_NAME: &str = "aster-media-worker";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TrackInfo {
    pub(crate) app_id: String,
    pub(crate) title: String,
    pub(crate) artist: String,
    pub(crate) playing: bool,
    pub(crate) source_label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MediaIssue {
    PermissionDenied,
    // Produced by the multi-source macOS backend (and cross-platform worker tests).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    PartialPermissionDenied,
    CommandFailed,
    Unavailable,
    WorkerStopped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MediaSnapshot {
    pub(crate) track: Option<TrackInfo>,
    pub(crate) issue: Option<MediaIssue>,
}

#[derive(Debug)]
pub(crate) enum MediaCommand {
    SetPlaying { app_id: String, playing: bool },
    Refresh,
    Shutdown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MediaPhase {
    Disconnected,
    Connecting,
    Connected,
    Stopped,
}

pub(crate) trait MediaSource: Send {
    fn snapshot(&mut self) -> Result<MediaSnapshot, MediaIssue>;
    fn set_playing(&mut self, app_id: &str, playing: bool) -> Result<(), MediaIssue>;
    fn refresh(&mut self) {}
}

pub(crate) type SourceFactory =
    Arc<dyn Fn() -> Result<Box<dyn MediaSource>, MediaIssue> + Send + Sync>;
pub(crate) type WorkerLauncher = Arc<
    dyn Fn(SourceFactory, Receiver<MediaCommand>, Sender<MediaSnapshot>, Waker) -> bool
        + Send
        + Sync,
>;

pub(crate) fn platform_factory() -> SourceFactory {
    #[cfg(windows)]
    {
        Arc::new(windows::create_source)
    }
    #[cfg(target_os = "macos")]
    {
        Arc::new(|| Ok(Box::new(macos::MacosMediaSource::new())))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Arc::new(|| Err(MediaIssue::Unavailable))
    }
}

fn unavailable_factory() -> SourceFactory {
    Arc::new(|| Err(MediaIssue::Unavailable))
}

fn platform_poll_interval() -> Duration {
    if cfg!(target_os = "macos") {
        Duration::from_secs(2)
    } else {
        Duration::from_secs(1)
    }
}

fn default_launcher() -> WorkerLauncher {
    Arc::new(|factory, cmd_rx, evt_tx, waker| {
        thread::Builder::new()
            .name(WORKER_NAME.to_owned())
            .spawn(move || {
                run_worker(factory, cmd_rx, evt_tx, waker, platform_poll_interval());
            })
            .is_ok()
    })
}

pub(crate) struct MediaBridge {
    phase: MediaPhase,
    track: Option<TrackInfo>,
    issue: Option<MediaIssue>,
    cmd_tx: Option<Sender<MediaCommand>>,
    evt_rx: Option<Receiver<MediaSnapshot>>,
    factory: SourceFactory,
    launcher: WorkerLauncher,
}

impl Default for MediaBridge {
    fn default() -> Self {
        // Safe default for previews and tests: never touches an OS media API on Connect.
        Self::with_parts(unavailable_factory(), default_launcher())
    }
}

impl MediaBridge {
    pub(crate) fn with_factory(factory: SourceFactory) -> Self {
        Self::with_parts(factory, default_launcher())
    }

    fn with_parts(factory: SourceFactory, launcher: WorkerLauncher) -> Self {
        Self {
            phase: MediaPhase::Disconnected,
            track: None,
            issue: None,
            cmd_tx: None,
            evt_rx: None,
            factory,
            launcher,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_test_launcher(launcher: WorkerLauncher) -> Self {
        Self::with_parts(unavailable_factory(), launcher)
    }

    pub(crate) fn phase(&self) -> MediaPhase {
        self.phase
    }

    pub(crate) fn track(&self) -> Option<&TrackInfo> {
        self.track.as_ref()
    }

    pub(crate) fn issue(&self) -> Option<MediaIssue> {
        self.issue
    }

    pub(crate) fn connect(&mut self, waker: Waker) {
        if matches!(self.phase, MediaPhase::Connecting | MediaPhase::Connected)
            && self.cmd_tx.is_some()
        {
            return;
        }

        self.cmd_tx = None;
        self.evt_rx = None;
        self.track = None;
        self.issue = None;

        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        self.cmd_tx = Some(cmd_tx);
        self.evt_rx = Some(evt_rx);
        self.phase = MediaPhase::Connecting;

        if !(self.launcher)(self.factory.clone(), cmd_rx, evt_tx, waker) {
            self.mark_stopped();
        }
    }

    pub(crate) fn poll(&mut self) {
        let mut disconnected = false;
        while let Some(rx) = self.evt_rx.as_ref() {
            match rx.try_recv() {
                Ok(snapshot) => {
                    self.track = snapshot.track;
                    self.issue = snapshot.issue;
                    self.phase = MediaPhase::Connected;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        if disconnected {
            self.mark_stopped();
        }
    }

    pub(crate) fn set_playing(&mut self, playing: bool) {
        let Some(track) = self.track.clone() else {
            return;
        };
        let Some(tx) = self.cmd_tx.as_ref() else {
            return;
        };
        let sent = tx.send(MediaCommand::SetPlaying {
            app_id: track.app_id,
            playing,
        });
        if sent.is_err() {
            self.mark_stopped();
        }
    }

    pub(crate) fn retry(&mut self) {
        let Some(tx) = self.cmd_tx.as_ref() else {
            return;
        };
        let sent = tx.send(MediaCommand::Refresh);
        if sent.is_err() {
            self.mark_stopped();
        }
    }

    fn mark_stopped(&mut self) {
        self.cmd_tx = None;
        self.evt_rx = None;
        self.track = None;
        self.issue = Some(MediaIssue::WorkerStopped);
        self.phase = MediaPhase::Stopped;
    }
}

impl Drop for MediaBridge {
    fn drop(&mut self) {
        if let Some(tx) = self.cmd_tx.take() {
            let _ = tx.send(MediaCommand::Shutdown);
            drop(tx);
        }
        self.evt_rx = None;
    }
}

enum NextStep {
    Poll { force: bool, refresh: bool },
    AlreadyQueried(MediaSnapshot),
}

fn run_worker(
    factory: SourceFactory,
    cmd_rx: Receiver<MediaCommand>,
    evt_tx: Sender<MediaSnapshot>,
    waker: Waker,
    poll_interval: Duration,
) {
    let mut source: Option<Box<dyn MediaSource>> = None;
    let mut last_sent: Option<MediaSnapshot> = None;
    let mut step = NextStep::Poll {
        force: true,
        refresh: false,
    };

    loop {
        if source.is_none() {
            match factory() {
                Ok(created) => {
                    source = Some(created);
                    step = NextStep::Poll {
                        force: true,
                        refresh: false,
                    };
                }
                Err(issue) => {
                    let snapshot = MediaSnapshot {
                        track: None,
                        issue: Some(issue),
                    };
                    if !emit_snapshot(&mut last_sent, &evt_tx, &waker, snapshot, true) {
                        return;
                    }
                    if !wait_for_refresh(&cmd_rx) {
                        return;
                    }
                    continue;
                }
            }
        }

        let (snapshot, force_emit) = match step {
            NextStep::Poll { force, refresh } => match source.as_mut() {
                Some(active_source) => {
                    if refresh {
                        active_source.refresh();
                    }
                    (read_snapshot(active_source.as_mut()), force)
                }
                None => (
                    MediaSnapshot {
                        track: None,
                        issue: Some(MediaIssue::Unavailable),
                    },
                    force,
                ),
            },
            NextStep::AlreadyQueried(snapshot) => (snapshot, true),
        };
        // Only a full permission failure without a usable track parks the worker.
        let permission_denied =
            snapshot.track.is_none() && snapshot.issue == Some(MediaIssue::PermissionDenied);
        if !emit_snapshot(&mut last_sent, &evt_tx, &waker, snapshot, force_emit) {
            return;
        }

        if permission_denied {
            if !wait_for_refresh(&cmd_rx) {
                return;
            }
            step = NextStep::Poll {
                force: true,
                refresh: true,
            };
            continue;
        }

        step = match cmd_rx.recv_timeout(poll_interval) {
            Ok(MediaCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(MediaCommand::Refresh) => NextStep::Poll {
                force: true,
                refresh: true,
            },
            Ok(MediaCommand::SetPlaying { app_id, playing }) => {
                if let Some(active_source) = source.as_mut() {
                    let command_result =
                        active_source
                            .set_playing(&app_id, playing)
                            .map_err(|issue| match issue {
                                MediaIssue::Unavailable => MediaIssue::CommandFailed,
                                other => other,
                            });
                    let mut snapshot = read_snapshot(active_source.as_mut());
                    if let Err(command_issue) = command_result {
                        if command_issue == MediaIssue::PermissionDenied {
                            snapshot = MediaSnapshot {
                                track: None,
                                issue: Some(MediaIssue::PermissionDenied),
                            };
                        } else if snapshot.issue.is_none() {
                            snapshot.issue = Some(command_issue);
                        }
                    }
                    NextStep::AlreadyQueried(snapshot)
                } else {
                    NextStep::Poll {
                        force: true,
                        refresh: false,
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => NextStep::Poll {
                force: false,
                refresh: false,
            },
        };
    }
}

fn read_snapshot(source: &mut dyn MediaSource) -> MediaSnapshot {
    match source.snapshot() {
        Ok(snapshot) => snapshot,
        Err(issue) => MediaSnapshot {
            track: None,
            issue: Some(issue),
        },
    }
}

fn emit_snapshot(
    last_sent: &mut Option<MediaSnapshot>,
    evt_tx: &Sender<MediaSnapshot>,
    waker: &Waker,
    snapshot: MediaSnapshot,
    force: bool,
) -> bool {
    if !force && last_sent.as_ref() == Some(&snapshot) {
        return true;
    }
    if evt_tx.send(snapshot.clone()).is_err() {
        return false;
    }
    *last_sent = Some(snapshot);
    waker.wake();
    true
}

fn wait_for_refresh(cmd_rx: &Receiver<MediaCommand>) -> bool {
    loop {
        match cmd_rx.recv() {
            Ok(MediaCommand::Refresh) => return true,
            Ok(MediaCommand::Shutdown) | Err(_) => return false,
            Ok(MediaCommand::SetPlaying { .. }) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn snapshot(track: Option<TrackInfo>) -> MediaSnapshot {
        MediaSnapshot { track, issue: None }
    }

    fn sample_track(playing: bool) -> TrackInfo {
        TrackInfo {
            app_id: "test.player".to_owned(),
            title: "Fixture title".to_owned(),
            artist: "Fixture artist".to_owned(),
            playing,
            source_label: "Fixture".to_owned(),
        }
    }

    type SnapshotAnswer = Result<MediaSnapshot, MediaIssue>;
    type CommandAnswer = Result<(), MediaIssue>;

    #[derive(Clone)]
    struct FakeSourceIo {
        snapshot_requests: Sender<usize>,
        snapshot_answers: Arc<Mutex<Receiver<SnapshotAnswer>>>,
        command_calls: Sender<(String, bool)>,
        command_answers: Arc<Mutex<Receiver<CommandAnswer>>>,
        refresh_calls: Sender<()>,
    }

    struct FakeDriver {
        snapshot_requests: Receiver<usize>,
        snapshot_answers: Sender<SnapshotAnswer>,
        command_calls: Receiver<(String, bool)>,
        command_answers: Sender<CommandAnswer>,
        refresh_calls: Receiver<()>,
    }

    struct FakeSource {
        io: FakeSourceIo,
        calls: usize,
    }

    impl MediaSource for FakeSource {
        fn snapshot(&mut self) -> Result<MediaSnapshot, MediaIssue> {
            self.calls += 1;
            let _ = self.io.snapshot_requests.send(self.calls);
            self.io
                .snapshot_answers
                .lock()
                .expect("snapshot answer lock")
                .recv_timeout(Duration::from_secs(3))
                .expect("scripted snapshot answer")
        }

        fn set_playing(&mut self, app_id: &str, playing: bool) -> Result<(), MediaIssue> {
            let _ = self.io.command_calls.send((app_id.to_owned(), playing));
            self.io
                .command_answers
                .lock()
                .expect("command answer lock")
                .recv_timeout(Duration::from_secs(3))
                .expect("scripted command answer")
        }

        fn refresh(&mut self) {
            let _ = self.io.refresh_calls.send(());
        }
    }

    fn fake_source_factory() -> (SourceFactory, FakeDriver) {
        let (snap_req_tx, snap_req_rx) = mpsc::channel();
        let (snap_ans_tx, snap_ans_rx) = mpsc::channel();
        let (cmd_call_tx, cmd_call_rx) = mpsc::channel();
        let (cmd_ans_tx, cmd_ans_rx) = mpsc::channel();
        let (refresh_tx, refresh_rx) = mpsc::channel();
        let io = FakeSourceIo {
            snapshot_requests: snap_req_tx,
            snapshot_answers: Arc::new(Mutex::new(snap_ans_rx)),
            command_calls: cmd_call_tx,
            command_answers: Arc::new(Mutex::new(cmd_ans_rx)),
            refresh_calls: refresh_tx,
        };
        let factory: SourceFactory = Arc::new(move || {
            Ok(Box::new(FakeSource {
                io: io.clone(),
                calls: 0,
            }))
        });
        (
            factory,
            FakeDriver {
                snapshot_requests: snap_req_rx,
                snapshot_answers: snap_ans_tx,
                command_calls: cmd_call_rx,
                command_answers: cmd_ans_tx,
                refresh_calls: refresh_rx,
            },
        )
    }

    struct TestWorker {
        cmd_tx: Sender<MediaCommand>,
        evt_rx: Receiver<MediaSnapshot>,
        wake_rx: Receiver<()>,
        wakes: Arc<AtomicUsize>,
        done_rx: Receiver<()>,
        handle: Option<thread::JoinHandle<()>>,
    }

    impl TestWorker {
        fn finish(mut self) {
            let _ = self.cmd_tx.send(MediaCommand::Shutdown);
            self.done_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("worker exits after Shutdown");
            self.handle
                .take()
                .expect("worker handle")
                .join()
                .expect("worker did not panic");
        }
    }

    impl Drop for TestWorker {
        fn drop(&mut self) {
            let _ = self.cmd_tx.send(MediaCommand::Shutdown);
        }
    }

    fn spawn_test_worker(factory: SourceFactory, interval: Duration) -> TestWorker {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        let (wake_tx, wake_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let wakes = Arc::new(AtomicUsize::new(0));
        let thread_wakes = wakes.clone();
        let waker = Waker::new(move || {
            thread_wakes.fetch_add(1, Ordering::SeqCst);
            let _ = wake_tx.send(());
        });
        let handle = thread::spawn(move || {
            run_worker(factory, cmd_rx, evt_tx, waker, interval);
            let _ = done_tx.send(());
        });
        TestWorker {
            cmd_tx,
            evt_rx,
            wake_rx,
            wakes,
            done_rx,
            handle: Some(handle),
        }
    }

    #[test]
    fn worker_wakes_after_send_and_deduplicates_steady_snapshots() {
        let (factory, driver) = fake_source_factory();
        let worker = spawn_test_worker(factory, Duration::from_millis(20));
        let track = sample_track(true);

        assert_eq!(
            driver
                .snapshot_requests
                .recv_timeout(Duration::from_secs(2)),
            Ok(1)
        );
        driver
            .snapshot_answers
            .send(Ok(snapshot(Some(track.clone()))))
            .expect("worker waiting for answer");
        let first = worker
            .evt_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("initial snapshot");
        assert_eq!(first.track, Some(track.clone()));
        worker
            .wake_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("wake after initial send");

        for expected_call in 2..=5 {
            assert_eq!(
                driver
                    .snapshot_requests
                    .recv_timeout(Duration::from_secs(2)),
                Ok(expected_call)
            );
            assert_eq!(worker.wakes.load(Ordering::SeqCst), 1);
            assert_eq!(worker.wake_rx.try_recv(), Err(TryRecvError::Empty));
            assert_eq!(worker.evt_rx.try_recv(), Err(TryRecvError::Empty));
            if expected_call < 5 {
                driver
                    .snapshot_answers
                    .send(Ok(snapshot(Some(track.clone()))))
                    .expect("worker waiting for answer");
            }
        }

        driver
            .snapshot_answers
            .send(Ok(snapshot(Some(track.clone()))))
            .expect("fifth identical answer");
        // Request 6 proves the worker finished the fifth send/dedup decision.
        assert_eq!(
            driver
                .snapshot_requests
                .recv_timeout(Duration::from_secs(2)),
            Ok(6)
        );
        assert_eq!(worker.wakes.load(Ordering::SeqCst), 1);
        assert_eq!(worker.wake_rx.try_recv(), Err(TryRecvError::Empty));
        assert_eq!(worker.evt_rx.try_recv(), Err(TryRecvError::Empty));
        driver
            .snapshot_answers
            .send(Ok(snapshot(Some(track))))
            .expect("sixth identical answer releases worker for Shutdown");
        worker.finish();
    }

    #[test]
    fn worker_handles_commands_immediately_and_reports_command_failure_with_real_track() {
        let (factory, driver) = fake_source_factory();
        let worker = spawn_test_worker(factory, Duration::from_secs(60));
        let playing = sample_track(true);
        let paused = sample_track(false);

        assert_eq!(
            driver
                .snapshot_requests
                .recv_timeout(Duration::from_secs(2)),
            Ok(1)
        );
        driver
            .snapshot_answers
            .send(Ok(snapshot(Some(playing.clone()))))
            .expect("initial answer");
        assert_eq!(
            worker.evt_rx.recv_timeout(Duration::from_secs(2)),
            Ok(MediaSnapshot {
                track: Some(playing.clone()),
                issue: None,
            })
        );
        worker
            .wake_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("initial wake");

        worker
            .cmd_tx
            .send(MediaCommand::SetPlaying {
                app_id: "test.player".to_owned(),
                playing: false,
            })
            .expect("send SetPlaying");
        assert_eq!(
            driver.command_calls.recv_timeout(Duration::from_secs(2)),
            Ok(("test.player".to_owned(), false))
        );
        driver.command_answers.send(Ok(())).expect("command answer");
        assert_eq!(
            driver
                .snapshot_requests
                .recv_timeout(Duration::from_secs(2)),
            Ok(2),
            "command must be followed immediately by a query, not the 60s timer"
        );
        driver
            .snapshot_answers
            .send(Ok(snapshot(Some(paused.clone()))))
            .expect("post-command answer");
        assert_eq!(
            worker.evt_rx.recv_timeout(Duration::from_secs(2)),
            Ok(MediaSnapshot {
                track: Some(paused),
                issue: None,
            })
        );
        worker
            .wake_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("command result wake");

        worker
            .cmd_tx
            .send(MediaCommand::SetPlaying {
                app_id: "test.player".to_owned(),
                playing: false,
            })
            .expect("send second SetPlaying");
        assert!(
            driver
                .command_calls
                .recv_timeout(Duration::from_secs(2))
                .is_ok()
        );
        driver
            .command_answers
            .send(Err(MediaIssue::CommandFailed))
            .expect("command failure answer");
        assert_eq!(
            driver
                .snapshot_requests
                .recv_timeout(Duration::from_secs(2)),
            Ok(3)
        );
        driver
            .snapshot_answers
            .send(Ok(snapshot(Some(playing.clone()))))
            .expect("state after rejected command");
        assert_eq!(
            worker.evt_rx.recv_timeout(Duration::from_secs(2)),
            Ok(MediaSnapshot {
                track: Some(playing),
                issue: Some(MediaIssue::CommandFailed),
            })
        );
        worker
            .wake_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("command failure wake");

        worker.finish();
    }

    #[test]
    fn permission_denied_stops_polling_and_only_refresh_retries() {
        let (factory, driver) = fake_source_factory();
        let worker = spawn_test_worker(factory, Duration::from_millis(10));

        assert_eq!(
            driver
                .snapshot_requests
                .recv_timeout(Duration::from_secs(2)),
            Ok(1)
        );
        driver
            .snapshot_answers
            .send(Err(MediaIssue::PermissionDenied))
            .expect("permission answer");
        assert_eq!(
            worker.evt_rx.recv_timeout(Duration::from_secs(2)),
            Ok(MediaSnapshot {
                track: None,
                issue: Some(MediaIssue::PermissionDenied),
            })
        );
        worker
            .wake_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("permission wake");

        // Guard timeout only: a 10ms poll interval would fire repeatedly if not parked.
        assert!(
            driver
                .snapshot_requests
                .recv_timeout(Duration::from_millis(60))
                .is_err(),
            "permission denial must not keep polling on the timer"
        );

        worker
            .cmd_tx
            .send(MediaCommand::SetPlaying {
                app_id: "test.player".to_owned(),
                playing: false,
            })
            .expect("queued command while parked");
        worker
            .cmd_tx
            .send(MediaCommand::Refresh)
            .expect("explicit refresh");

        assert_eq!(
            driver
                .snapshot_requests
                .recv_timeout(Duration::from_secs(2)),
            Ok(2)
        );
        assert_eq!(driver.command_calls.try_recv(), Err(TryRecvError::Empty));
        let recovered = sample_track(true);
        driver
            .snapshot_answers
            .send(Ok(snapshot(Some(recovered.clone()))))
            .expect("recovery answer");
        assert_eq!(
            worker.evt_rx.recv_timeout(Duration::from_secs(2)),
            Ok(MediaSnapshot {
                track: Some(recovered),
                issue: None,
            })
        );
        worker
            .wake_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("recovery wake");
        worker.finish();
    }

    #[test]
    fn partial_permission_keeps_polling_and_control_and_refresh_calls_source() {
        let (factory, driver) = fake_source_factory();
        let worker = spawn_test_worker(factory, Duration::from_millis(20));
        let playing = sample_track(true);

        assert_eq!(
            driver
                .snapshot_requests
                .recv_timeout(Duration::from_secs(2)),
            Ok(1)
        );
        driver
            .snapshot_answers
            .send(Ok(MediaSnapshot {
                track: Some(playing.clone()),
                issue: Some(MediaIssue::PartialPermissionDenied),
            }))
            .expect("initial partial answer");
        assert_eq!(
            worker.evt_rx.recv_timeout(Duration::from_secs(2)),
            Ok(MediaSnapshot {
                track: Some(playing.clone()),
                issue: Some(MediaIssue::PartialPermissionDenied),
            })
        );
        worker
            .wake_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("initial wake");

        // A healthy source continues to be polled despite the partial issue.
        assert_eq!(
            driver
                .snapshot_requests
                .recv_timeout(Duration::from_secs(2)),
            Ok(2)
        );
        // Queue the command while query 2 is still blocked so the immediate command
        // step cannot race the short test poll timer.
        worker
            .cmd_tx
            .send(MediaCommand::SetPlaying {
                app_id: "test.player".to_owned(),
                playing: true,
            })
            .expect("send healthy source command");
        let mut paused = sample_track(false);
        driver
            .snapshot_answers
            .send(Ok(MediaSnapshot {
                track: Some(paused.clone()),
                issue: Some(MediaIssue::PartialPermissionDenied),
            }))
            .expect("second partial answer");
        assert_eq!(
            worker.evt_rx.recv_timeout(Duration::from_secs(2)),
            Ok(MediaSnapshot {
                track: Some(paused.clone()),
                issue: Some(MediaIssue::PartialPermissionDenied),
            })
        );
        assert_eq!(
            driver.command_calls.recv_timeout(Duration::from_secs(2)),
            Ok(("test.player".to_owned(), true))
        );
        driver.command_answers.send(Ok(())).expect("command answer");
        assert_eq!(
            driver
                .snapshot_requests
                .recv_timeout(Duration::from_secs(2)),
            Ok(3)
        );
        worker
            .cmd_tx
            .send(MediaCommand::Refresh)
            .expect("queue refresh while post-command query is pending");
        paused.playing = true;
        driver
            .snapshot_answers
            .send(Ok(MediaSnapshot {
                track: Some(paused.clone()),
                issue: Some(MediaIssue::PartialPermissionDenied),
            }))
            .expect("post-command partial answer");
        assert_eq!(
            worker.evt_rx.recv_timeout(Duration::from_secs(2)),
            Ok(MediaSnapshot {
                track: Some(paused),
                issue: Some(MediaIssue::PartialPermissionDenied),
            })
        );

        driver
            .refresh_calls
            .recv_timeout(Duration::from_secs(2))
            .expect("Refresh calls MediaSource::refresh before snapshot");
        assert_eq!(
            driver
                .snapshot_requests
                .recv_timeout(Duration::from_secs(2)),
            Ok(4)
        );
        driver
            .snapshot_answers
            .send(Ok(snapshot(Some(playing.clone()))))
            .expect("clean snapshot after retry");
        assert_eq!(
            worker.evt_rx.recv_timeout(Duration::from_secs(2)),
            Ok(snapshot(Some(playing)))
        );
        worker.finish();
    }

    #[test]
    fn command_permission_denied_wins_over_post_query_and_parks_until_refresh() {
        for post_query in [
            Err(MediaIssue::Unavailable),
            Ok(snapshot(Some(sample_track(false)))),
        ] {
            let (factory, driver) = fake_source_factory();
            let worker = spawn_test_worker(factory, Duration::from_millis(10));
            assert_eq!(
                driver
                    .snapshot_requests
                    .recv_timeout(Duration::from_secs(2)),
                Ok(1)
            );
            driver
                .snapshot_answers
                .send(Ok(snapshot(Some(sample_track(true)))))
                .expect("initial answer");
            assert_eq!(
                worker.evt_rx.recv_timeout(Duration::from_secs(2)),
                Ok(snapshot(Some(sample_track(true))))
            );

            worker
                .cmd_tx
                .send(MediaCommand::SetPlaying {
                    app_id: "test.player".to_owned(),
                    playing: false,
                })
                .expect("send SetPlaying");
            assert!(
                driver
                    .command_calls
                    .recv_timeout(Duration::from_secs(2))
                    .is_ok()
            );
            driver
                .command_answers
                .send(Err(MediaIssue::PermissionDenied))
                .expect("permission command error");
            assert_eq!(
                driver
                    .snapshot_requests
                    .recv_timeout(Duration::from_secs(2)),
                Ok(2)
            );
            driver
                .snapshot_answers
                .send(post_query)
                .expect("post-command snapshot answer");
            assert_eq!(
                worker.evt_rx.recv_timeout(Duration::from_secs(2)),
                Ok(MediaSnapshot {
                    track: None,
                    issue: Some(MediaIssue::PermissionDenied),
                })
            );
            assert!(worker.wake_rx.recv_timeout(Duration::from_secs(2)).is_ok());
            assert!(
                driver
                    .snapshot_requests
                    .recv_timeout(Duration::from_millis(60))
                    .is_err(),
                "command PermissionDenied must park even if post-query succeeded or was Unavailable"
            );

            worker
                .cmd_tx
                .send(MediaCommand::Refresh)
                .expect("refresh after command permission denial");
            driver
                .refresh_calls
                .recv_timeout(Duration::from_secs(2))
                .expect("parked Refresh calls source.refresh");
            assert_eq!(
                driver
                    .snapshot_requests
                    .recv_timeout(Duration::from_secs(2)),
                Ok(3)
            );
            driver
                .snapshot_answers
                .send(Ok(snapshot(Some(sample_track(false)))))
                .expect("recovery answer");
            assert_eq!(
                worker.evt_rx.recv_timeout(Duration::from_secs(2)),
                Ok(snapshot(Some(sample_track(false))))
            );
            worker.finish();
        }
    }

    struct StaticSource(TrackInfo);

    impl MediaSource for StaticSource {
        fn snapshot(&mut self) -> Result<MediaSnapshot, MediaIssue> {
            Ok(snapshot(Some(self.0.clone())))
        }

        fn set_playing(&mut self, _app_id: &str, _playing: bool) -> Result<(), MediaIssue> {
            Ok(())
        }
    }

    #[test]
    fn initialization_failure_is_nonfatal_and_refresh_retries_factory_on_worker_thread() {
        let calls = Arc::new(AtomicUsize::new(0));
        let (init_thread_tx, init_thread_rx) = mpsc::channel();
        let factory_calls = calls.clone();
        let factory: SourceFactory = Arc::new(move || {
            let attempt = factory_calls.fetch_add(1, Ordering::SeqCst);
            let _ = init_thread_tx.send(thread::current().id());
            if attempt == 0 {
                Err(MediaIssue::Unavailable)
            } else {
                Ok(Box::new(StaticSource(sample_track(false))))
            }
        });
        let worker = spawn_test_worker(factory, Duration::from_secs(60));

        assert_eq!(
            worker.evt_rx.recv_timeout(Duration::from_secs(2)),
            Ok(MediaSnapshot {
                track: None,
                issue: Some(MediaIssue::Unavailable),
            })
        );
        worker
            .wake_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("init failure wake");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let first_init_thread = init_thread_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("first init thread id");
        assert_ne!(first_init_thread, thread::current().id());

        worker
            .cmd_tx
            .send(MediaCommand::Refresh)
            .expect("refresh init");
        let track_event = worker
            .evt_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("recovered snapshot");
        assert_eq!(track_event.track, Some(sample_track(false)));
        worker
            .wake_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("recovery wake");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        let second_init_thread = init_thread_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("second init thread id");
        assert_eq!(first_init_thread, second_init_thread);
        assert_ne!(second_init_thread, thread::current().id());
        worker.finish();
    }

    struct BlockingSource {
        entered: Sender<()>,
        release: Arc<Mutex<Receiver<()>>>,
    }

    impl MediaSource for BlockingSource {
        fn snapshot(&mut self) -> Result<MediaSnapshot, MediaIssue> {
            let _ = self.entered.send(());
            let _ = self
                .release
                .lock()
                .expect("release lock")
                .recv_timeout(Duration::from_secs(3));
            Ok(snapshot(None))
        }

        fn set_playing(&mut self, _app_id: &str, _playing: bool) -> Result<(), MediaIssue> {
            Ok(())
        }
    }

    #[test]
    fn bridge_drop_closes_channels_sends_shutdown_and_never_joins_stuck_worker() {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release = Arc::new(Mutex::new(release_rx));
        let factory: SourceFactory = Arc::new(move || {
            Ok(Box::new(BlockingSource {
                entered: entered_tx.clone(),
                release: release.clone(),
            }))
        });
        let worker_handle: Arc<Mutex<Option<thread::JoinHandle<()>>>> = Arc::new(Mutex::new(None));
        let handle_slot = worker_handle.clone();
        let (done_tx, done_rx) = mpsc::channel();
        let launcher: WorkerLauncher = Arc::new(move |factory, cmd_rx, evt_tx, waker| {
            let done_tx = done_tx.clone();
            match thread::Builder::new().spawn(move || {
                run_worker(factory, cmd_rx, evt_tx, waker, Duration::from_secs(60));
                let _ = done_tx.send(());
            }) {
                Ok(handle) => {
                    *handle_slot.lock().expect("handle slot") = Some(handle);
                    true
                }
                Err(_) => false,
            }
        });

        let mut bridge = MediaBridge::with_parts(factory, launcher);
        bridge.connect(Waker::new(|| {}));
        entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("worker entered blocking snapshot");

        let (dropped_tx, dropped_rx) = mpsc::channel();
        let dropper = thread::spawn(move || {
            drop(bridge);
            let _ = dropped_tx.send(());
        });
        dropped_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("Drop must return while worker is still blocked");
        assert!(done_rx.try_recv().is_err(), "worker was not yet released");

        release_tx.send(()).expect("release worker");
        done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("worker exits after released call and closed channels");
        worker_handle
            .lock()
            .expect("handle slot")
            .take()
            .expect("worker handle")
            .join()
            .expect("worker thread");
        dropper.join().expect("dropper thread");
    }

    #[test]
    fn bridge_connect_is_idempotent_and_stopped_bridge_can_reconnect() {
        let slots = Arc::new(Mutex::new(Vec::new()));
        let launcher_slots = slots.clone();
        let launches = Arc::new(AtomicUsize::new(0));
        let launcher_count = launches.clone();
        let launcher: WorkerLauncher = Arc::new(move |_factory, cmd_rx, evt_tx, _waker| {
            launcher_count.fetch_add(1, Ordering::SeqCst);
            launcher_slots
                .lock()
                .expect("peer slots")
                .push((cmd_rx, evt_tx));
            true
        });
        let mut bridge = MediaBridge::with_test_launcher(launcher);
        assert_eq!(bridge.phase(), MediaPhase::Disconnected);

        bridge.connect(Waker::new(|| {}));
        bridge.connect(Waker::new(|| {}));
        assert_eq!(launches.load(Ordering::SeqCst), 1);
        assert_eq!(bridge.phase(), MediaPhase::Connecting);

        let (cmd_rx, evt_tx) = slots.lock().expect("peer slots").remove(0);
        drop(evt_tx);
        bridge.poll();
        assert_eq!(bridge.phase(), MediaPhase::Stopped);
        assert_eq!(bridge.issue(), Some(MediaIssue::WorkerStopped));
        assert_eq!(bridge.track(), None);
        drop(cmd_rx);

        bridge.connect(Waker::new(|| {}));
        assert_eq!(launches.load(Ordering::SeqCst), 2);
        assert_eq!(bridge.phase(), MediaPhase::Connecting);
        drop(bridge);
    }

    #[test]
    fn launcher_returning_false_enters_stopped_and_can_reconnect() {
        let launches = Arc::new(AtomicUsize::new(0));
        let launcher_count = launches.clone();
        let peers = Arc::new(Mutex::new(Vec::new()));
        let launcher_peers = peers.clone();
        let launcher: WorkerLauncher = Arc::new(move |_factory, cmd_rx, evt_tx, _waker| {
            if launcher_count.fetch_add(1, Ordering::SeqCst) == 0 {
                false
            } else {
                launcher_peers
                    .lock()
                    .expect("launcher peers")
                    .push((cmd_rx, evt_tx));
                true
            }
        });

        let mut bridge = MediaBridge::with_test_launcher(launcher);
        bridge.connect(Waker::new(|| {}));
        assert_eq!(launches.load(Ordering::SeqCst), 1);
        assert_eq!(bridge.phase(), MediaPhase::Stopped);
        assert_eq!(bridge.issue(), Some(MediaIssue::WorkerStopped));
        assert_eq!(bridge.track(), None);

        bridge.connect(Waker::new(|| {}));
        assert_eq!(launches.load(Ordering::SeqCst), 2);
        assert_eq!(bridge.phase(), MediaPhase::Connecting);
        bridge.connect(Waker::new(|| {}));
        assert_eq!(launches.load(Ordering::SeqCst), 2);
        assert_eq!(peers.lock().expect("launcher peers").len(), 1);
    }

    #[test]
    fn old_worker_event_sender_cannot_pollute_reconnected_bridge() {
        let slots = Arc::new(Mutex::new(Vec::new()));
        let launcher_slots = slots.clone();
        let launcher: WorkerLauncher = Arc::new(move |_factory, cmd_rx, evt_tx, _waker| {
            launcher_slots
                .lock()
                .expect("peer slots")
                .push((cmd_rx, evt_tx));
            true
        });
        let mut bridge = MediaBridge::with_test_launcher(launcher);
        bridge.connect(Waker::new(|| {}));
        let (old_cmd_rx, old_evt_tx) = slots.lock().expect("peer slots").remove(0);
        let old_track = sample_track(true);
        old_evt_tx
            .send(snapshot(Some(old_track.clone())))
            .expect("old channel initially connected");
        bridge.poll();
        assert_eq!(bridge.track(), Some(&old_track));

        // Break only UI -> worker so Stopped happens while old_evt_tx remains alive.
        drop(old_cmd_rx);
        bridge.retry();
        assert_eq!(bridge.phase(), MediaPhase::Stopped);

        bridge.connect(Waker::new(|| {}));
        let (new_cmd_rx, new_evt_tx) = slots.lock().expect("peer slots").remove(0);
        let mut new_track = sample_track(false);
        new_track.title = "New session track".to_owned();
        new_evt_tx
            .send(snapshot(Some(new_track.clone())))
            .expect("new channel connected");
        bridge.poll();
        assert_eq!(bridge.phase(), MediaPhase::Connected);
        assert_eq!(bridge.track(), Some(&new_track));

        // The old sender is still alive, but its old receiver was replaced at reconnect.
        assert!(old_evt_tx.send(snapshot(Some(old_track))).is_err());
        bridge.poll();
        assert_eq!(bridge.phase(), MediaPhase::Connected);
        assert_eq!(bridge.track(), Some(&new_track));
        drop(new_cmd_rx);
    }
}
