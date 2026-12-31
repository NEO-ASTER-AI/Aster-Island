use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::{MediaIssue, MediaSnapshot, MediaSource, TrackInfo};

const OSASCRIPT: &str = "/usr/bin/osascript";
const PROCESS_DEADLINE: Duration = Duration::from_millis(1500);
const RETRY_WAIT_SLICE: Duration = Duration::from_millis(20);
const FIELD_SEPARATOR: char = '\x1f';
const NOT_RUNNING: &str = "NOT_RUNNING";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Player {
    Music,
    Spotify,
}

impl Player {
    fn from_app_id(app_id: &str) -> Option<Self> {
        match app_id {
            "com.apple.Music" => Some(Self::Music),
            "com.spotify.client" => Some(Self::Spotify),
            _ => None,
        }
    }

    fn app_id(self) -> &'static str {
        match self {
            Self::Music => "com.apple.Music",
            Self::Spotify => "com.spotify.client",
        }
    }

    fn script_name(self) -> &'static str {
        match self {
            Self::Music => "Music",
            Self::Spotify => "Spotify",
        }
    }

    fn source_label(self) -> &'static str {
        match self {
            Self::Music => "Music",
            Self::Spotify => "Spotify",
        }
    }
}

pub(super) struct MacosMediaSource {
    selected_app: Option<String>,
    denied_players: Vec<Player>,
}

impl MacosMediaSource {
    pub(super) fn new() -> Self {
        Self {
            selected_app: None,
            denied_players: Vec::new(),
        }
    }

    fn snapshot_with(
        &mut self,
        mut query: impl FnMut(Player) -> SourceQuery,
    ) -> Result<MediaSnapshot, MediaIssue> {
        // One serial worker owns this source, so child processes never overlap.
        let queries = [Player::Music, Player::Spotify].map(|player| {
            if self.denied_players.contains(&player) {
                SourceQuery::PermissionDenied
            } else {
                let result = query(player);
                if matches!(result, SourceQuery::PermissionDenied)
                    && !self.denied_players.contains(&player)
                {
                    self.denied_players.push(player);
                }
                result
            }
        });
        select_snapshot(&queries, &mut self.selected_app)
    }
}

impl MediaSource for MacosMediaSource {
    fn snapshot(&mut self) -> Result<MediaSnapshot, MediaIssue> {
        self.snapshot_with(query_player)
    }

    fn set_playing(&mut self, app_id: &str, playing: bool) -> Result<(), MediaIssue> {
        let Some(player) = Player::from_app_id(app_id) else {
            return Err(MediaIssue::CommandFailed);
        };
        match run_osascript(&command_script(player, playing)) {
            Ok(stdout) => {
                if stdout_text(&stdout) == NOT_RUNNING {
                    return Err(MediaIssue::CommandFailed);
                }
                self.selected_app = Some(app_id.to_owned());
                Ok(())
            }
            Err(RunError::PermissionDenied) => {
                if !self.denied_players.contains(&player) {
                    self.denied_players.push(player);
                }
                Err(MediaIssue::PermissionDenied)
            }
            Err(RunError::NotRunning | RunError::TimedOut | RunError::Failed) => {
                Err(MediaIssue::CommandFailed)
            }
        }
    }

    fn refresh(&mut self) {
        self.denied_players.clear();
    }
}

fn query_script(player: Player) -> String {
    let name = player.script_name();
    format!(
        r#"if application "{name}" is running then
    tell application "{name}"
        with timeout of 1 seconds
            set playerStateText to player state as string
            try
                set trackTitle to name of current track
                set trackArtist to artist of current track
            on error errorMessage number errorNumber
                if errorNumber is -1743 or errorNumber is -1712 or errorNumber is -600 or errorNumber is -609 then error errorMessage number errorNumber
                set trackTitle to ""
                set trackArtist to ""
            end try
            return playerStateText & (ASCII character 31) & trackTitle & (ASCII character 31) & trackArtist
        end timeout
    end tell
else
    return "{NOT_RUNNING}"
end if"#
    )
}

fn command_script(player: Player, playing: bool) -> String {
    let name = player.script_name();
    let verb = if playing { "play" } else { "pause" };
    format!(
        r#"if application "{name}" is running then
    tell application "{name}"
        with timeout of 1 seconds
            {verb}
        end timeout
    end tell
else
    return "{NOT_RUNNING}"
end if"#
    )
}

#[derive(Debug, PartialEq, Eq)]
enum RunError {
    PermissionDenied,
    NotRunning,
    TimedOut,
    Failed,
}

fn stdout_text(stdout: &[u8]) -> &str {
    let Ok(text) = std::str::from_utf8(stdout) else {
        return "";
    };
    strip_one_newline(text)
}

fn strip_one_newline(text: &str) -> &str {
    if let Some(rest) = text.strip_suffix("\r\n") {
        rest
    } else if let Some(rest) = text.strip_suffix('\n') {
        rest
    } else {
        text
    }
}

fn parse_query_output(stdout: &[u8], player: Player) -> Result<Option<TrackInfo>, MediaIssue> {
    let text = std::str::from_utf8(stdout).map_err(|_| MediaIssue::Unavailable)?;
    let body = strip_one_newline(text);
    if body == NOT_RUNNING {
        return Ok(None);
    }
    let fields: Vec<&str> = body.split(FIELD_SEPARATOR).collect();
    if fields.len() != 3 {
        return Err(MediaIssue::Unavailable);
    }
    let playing = match fields[0] {
        "playing" => true,
        "paused" | "stopped" => false,
        _ => return Err(MediaIssue::Unavailable),
    };
    if fields[0] == "stopped" && fields[1].is_empty() {
        return Ok(None);
    }
    Ok(Some(TrackInfo {
        app_id: player.app_id().to_owned(),
        title: fields[1].to_owned(),
        artist: fields[2].to_owned(),
        playing,
        source_label: player.source_label().to_owned(),
    }))
}

fn run_osascript(script: &str) -> Result<Vec<u8>, RunError> {
    let mut child = Command::new(OSASCRIPT)
        .arg("-e")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| RunError::Failed)?;

    let deadline = Instant::now() + PROCESS_DEADLINE;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                let output: Output = child.wait_with_output().map_err(|_| RunError::Failed)?;
                if output.status.success() {
                    return Ok(output.stdout);
                }
                return Err(classify_stderr(&output.stderr));
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(RunError::TimedOut);
                }
                thread::sleep(RETRY_WAIT_SLICE);
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RunError::Failed);
            }
        }
    }
}

fn classify_stderr(stderr: &[u8]) -> RunError {
    let text = String::from_utf8_lossy(stderr);
    if contains_error_number(&text, -1743) {
        RunError::PermissionDenied
    } else if contains_error_number(&text, -600) || contains_error_number(&text, -609) {
        RunError::NotRunning
    } else if contains_error_number(&text, -1712) {
        RunError::TimedOut
    } else {
        RunError::Failed
    }
}

fn contains_error_number(text: &str, code: i32) -> bool {
    let needle = code.to_string();
    text.match_indices(&needle).any(|(index, _)| {
        let before = text[..index].chars().next_back();
        let after = text[index + needle.len()..].chars().next();
        let boundary = |c: Option<char>| c.is_none_or(|ch| !ch.is_ascii_digit());
        boundary(before) && boundary(after)
    })
}

#[derive(Clone)]
enum SourceQuery {
    Track(TrackInfo),
    NotRunning,
    Unavailable,
    PermissionDenied,
}

fn query_player(player: Player) -> SourceQuery {
    match run_osascript(&query_script(player)) {
        Ok(stdout) => match parse_query_output(&stdout, player) {
            Ok(Some(track)) => SourceQuery::Track(track),
            Ok(None) => SourceQuery::NotRunning,
            Err(_) => SourceQuery::Unavailable,
        },
        Err(RunError::PermissionDenied) => SourceQuery::PermissionDenied,
        Err(RunError::NotRunning) => SourceQuery::NotRunning,
        Err(RunError::TimedOut | RunError::Failed) => SourceQuery::Unavailable,
    }
}

fn select_snapshot(
    queries: &[SourceQuery; 2],
    selected_app: &mut Option<String>,
) -> Result<MediaSnapshot, MediaIssue> {
    let permission_denied = queries
        .iter()
        .any(|query| matches!(query, SourceQuery::PermissionDenied));
    let tracks: Vec<&TrackInfo> = queries
        .iter()
        .filter_map(|query| match query {
            SourceQuery::Track(track) => Some(track),
            SourceQuery::NotRunning | SourceQuery::Unavailable | SourceQuery::PermissionDenied => {
                None
            }
        })
        .collect();

    let issue = permission_denied.then_some(MediaIssue::PartialPermissionDenied);
    if let Some(playing) = tracks.iter().find(|track| track.playing) {
        *selected_app = Some(playing.app_id.clone());
        return Ok(MediaSnapshot {
            track: Some((*playing).clone()),
            issue,
        });
    }

    if let Some(selected_id) = selected_app.as_deref()
        && let Some(selected) = tracks.iter().find(|track| track.app_id == selected_id)
    {
        return Ok(MediaSnapshot {
            track: Some((*selected).clone()),
            issue,
        });
    }

    if let Some(first) = tracks.first() {
        *selected_app = Some(first.app_id.clone());
        return Ok(MediaSnapshot {
            track: Some((*first).clone()),
            issue,
        });
    }

    *selected_app = None;
    if permission_denied {
        return Err(MediaIssue::PermissionDenied);
    }
    if queries
        .iter()
        .any(|query| matches!(query, SourceQuery::Unavailable))
    {
        return Err(MediaIssue::Unavailable);
    }
    Ok(MediaSnapshot {
        track: None,
        issue: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_stay_whitelisted_non_launching_and_time_bounded() {
        for player in [Player::Music, Player::Spotify] {
            let query = query_script(player);
            assert!(query.contains(&format!(
                "application \"{}\" is running",
                player.script_name()
            )));
            assert!(query.contains("with timeout of 1 seconds"));
            assert!(query.contains("ASCII character 31"));
            assert!(query.contains(
                "if errorNumber is -1743 or errorNumber is -1712 or errorNumber is -600 or errorNumber is -609 then error errorMessage number errorNumber"
            ));
            assert!(!query.contains("activate"));
            assert!(!query.contains("launch"));
            assert!(!query.contains("playpause"));

            for playing in [true, false] {
                let command = command_script(player, playing);
                assert!(command.contains("is running"));
                assert!(command.contains("with timeout of 1 seconds"));
                let verb = if playing { "play" } else { "pause" };
                assert!(command.contains(&format!("\n            {verb}\n")));
                assert!(!command.contains("playpause"));
                assert!(!command.contains("activate"));
                assert!(!command.contains("launch"));
            }
        }
    }

    #[test]
    fn strict_three_field_parser_preserves_whitespace_and_rejects_bad_output() {
        let text = format!(
            "paused{x}  A very long | \"quoted\"\ntitle {x}Artist, Name  \n",
            x = FIELD_SEPARATOR
        );
        let parsed = parse_query_output(text.as_bytes(), Player::Music)
            .expect("valid output")
            .expect("track present");
        assert_eq!(parsed.app_id, "com.apple.Music");
        assert_eq!(parsed.title, "  A very long | \"quoted\"\ntitle ");
        assert_eq!(parsed.artist, "Artist, Name  ");
        assert!(!parsed.playing);
        assert_eq!(parsed.source_label, "Music");

        let spotify = format!("playing{0}Title{0}Artist\n\n", FIELD_SEPARATOR);
        let spotify_track = parse_query_output(spotify.as_bytes(), Player::Spotify)
            .unwrap()
            .unwrap();
        assert_eq!(spotify_track.artist, "Artist\n");
        assert!(spotify_track.playing);

        assert_eq!(
            parse_query_output(b"NOT_RUNNING\n", Player::Music),
            Ok(None)
        );
        for invalid in [
            "playing\x1fonly-two".to_owned(),
            "playing\x1fa\x1fb\x1fextra".to_owned(),
            "unknown-state\x1fa\x1fb".to_owned(),
        ] {
            assert_eq!(
                parse_query_output(invalid.as_bytes(), Player::Music),
                Err(MediaIssue::Unavailable)
            );
        }
        assert_eq!(
            parse_query_output(&[0xff, 0xfe], Player::Music),
            Err(MediaIssue::Unavailable)
        );
    }

    #[test]
    fn error_codes_map_by_number_without_prefix_collisions() {
        assert_eq!(
            classify_stderr(b"execution error: Not authorized (-1743)"),
            RunError::PermissionDenied
        );
        assert_eq!(
            classify_stderr(b"execution error: localized message (-600)"),
            RunError::NotRunning
        );
        assert_eq!(
            classify_stderr(b"execution error: (-609)"),
            RunError::NotRunning
        );
        assert_eq!(
            classify_stderr(b"execution error: timed out (-1712)"),
            RunError::TimedOut
        );
        assert_eq!(
            classify_stderr(b"execution error: (-17430)"),
            RunError::Failed
        );
        assert_eq!(classify_stderr(b"unexpected failure"), RunError::Failed);
        assert!(contains_error_number("-1743", -1743));
        assert!(!contains_error_number("123174345", -1743));
    }

    fn track(app_id: &str, playing: bool) -> TrackInfo {
        TrackInfo {
            app_id: app_id.to_owned(),
            title: format!("Title {app_id}"),
            artist: "Artist".to_owned(),
            playing,
            source_label: "Source".to_owned(),
        }
    }

    #[test]
    fn selection_prefers_playing_then_keeps_selected_paused_source() {
        let mut selected = None;
        let music = track("com.apple.Music", true);
        let spotify = track("com.spotify.client", true);
        let chosen = select_snapshot(
            &[
                SourceQuery::Track(music.clone()),
                SourceQuery::Track(spotify.clone()),
            ],
            &mut selected,
        )
        .unwrap();
        assert_eq!(chosen.issue, None);
        assert_eq!(chosen.track.unwrap().app_id, "com.apple.Music");

        // Both paused: keep the currently selected source (Spotify was selected last).
        selected = Some("com.spotify.client".to_owned());
        let paused_music = track("com.apple.Music", false);
        let paused_spotify = track("com.spotify.client", false);
        let kept = select_snapshot(
            &[
                SourceQuery::Track(paused_music.clone()),
                SourceQuery::Track(paused_spotify.clone()),
            ],
            &mut selected,
        )
        .unwrap();
        assert_eq!(kept.issue, None);
        assert_eq!(kept.track.unwrap().app_id, "com.spotify.client");

        // Selected source exits: fall back to another available source; all stopped clears.
        let recovered = select_snapshot(
            &[SourceQuery::Track(paused_music), SourceQuery::NotRunning],
            &mut selected,
        )
        .unwrap();
        assert_eq!(recovered.track.unwrap().app_id, "com.apple.Music");
        assert_eq!(
            select_snapshot(
                &[SourceQuery::NotRunning, SourceQuery::NotRunning],
                &mut selected,
            ),
            Ok(MediaSnapshot {
                track: None,
                issue: None,
            })
        );
        assert_eq!(selected, None);

        assert_eq!(
            select_snapshot(
                &[SourceQuery::Unavailable, SourceQuery::NotRunning],
                &mut selected,
            ),
            Err(MediaIssue::Unavailable)
        );
    }

    #[test]
    fn single_source_denial_keeps_other_source_track_and_partial_issue() {
        for (denied, healthy_player, healthy_track) in [
            (0, Player::Spotify, track("com.spotify.client", true)),
            (1, Player::Music, track("com.apple.Music", true)),
        ] {
            let mut queries = [SourceQuery::NotRunning, SourceQuery::NotRunning];
            queries[denied] = SourceQuery::PermissionDenied;
            let healthy_index = 1 - denied;
            queries[healthy_index] = SourceQuery::Track(healthy_track.clone());
            let mut selected = None;
            let snapshot =
                select_snapshot(&queries, &mut selected).expect("healthy track survives");
            assert_eq!(snapshot.track, Some(healthy_track));
            assert_eq!(snapshot.issue, Some(MediaIssue::PartialPermissionDenied));

            let mut source = MacosMediaSource::new();
            let mut queried = Vec::new();
            let snapshot = source
                .snapshot_with(|player| {
                    queried.push(player);
                    if player == healthy_player {
                        queries[healthy_index].clone()
                    } else {
                        SourceQuery::PermissionDenied
                    }
                })
                .expect("healthy source survives source-level query");
            assert_eq!(snapshot.issue, Some(MediaIssue::PartialPermissionDenied));
            assert_eq!(queried, vec![Player::Music, Player::Spotify]);
        }

        assert_eq!(
            select_snapshot(
                &[SourceQuery::PermissionDenied, SourceQuery::PermissionDenied],
                &mut None,
            ),
            Err(MediaIssue::PermissionDenied)
        );
    }

    #[test]
    fn denied_source_is_skipped_until_refresh_requeries_both() {
        for deny_music in [true, false] {
            let denied_player = if deny_music {
                Player::Music
            } else {
                Player::Spotify
            };
            let healthy_player = if deny_music {
                Player::Spotify
            } else {
                Player::Music
            };
            let healthy = track(healthy_player.app_id(), true);
            let mut source = MacosMediaSource::new();

            let first = source
                .snapshot_with(|player| {
                    if player == denied_player {
                        SourceQuery::PermissionDenied
                    } else {
                        SourceQuery::Track(healthy.clone())
                    }
                })
                .expect("first healthy snapshot");
            assert_eq!(first.track, Some(healthy.clone()));
            assert_eq!(first.issue, Some(MediaIssue::PartialPermissionDenied));

            let mut periodic_queried = Vec::new();
            let second = source
                .snapshot_with(|player| {
                    periodic_queried.push(player);
                    assert_ne!(player, denied_player, "denied source must be skipped");
                    SourceQuery::Track(healthy.clone())
                })
                .expect("cached denial periodic snapshot");
            assert_eq!(periodic_queried, vec![healthy_player]);
            assert_eq!(second.issue, Some(MediaIssue::PartialPermissionDenied));

            // Simulate Refresh clearing the denied cache; now the denied app is authorized.
            source.refresh();
            assert!(source.denied_players.is_empty());
            let mut retry_queried = Vec::new();
            let recovered_track = track(denied_player.app_id(), true);
            let mut paused_healthy = healthy.clone();
            paused_healthy.playing = false;
            let recovered = source
                .snapshot_with(|player| {
                    retry_queried.push(player);
                    if player == denied_player {
                        SourceQuery::Track(recovered_track.clone())
                    } else {
                        SourceQuery::Track(paused_healthy.clone())
                    }
                })
                .expect("refresh re-probes both sources");
            assert_eq!(retry_queried, vec![Player::Music, Player::Spotify]);
            assert_eq!(recovered.issue, None);
            assert_eq!(recovered.track, Some(recovered_track));
        }
    }
}
