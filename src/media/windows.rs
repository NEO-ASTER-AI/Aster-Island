use super::{MediaIssue, MediaSnapshot, MediaSource, TrackInfo};
use windows::{
    Media::Control::{
        GlobalSystemMediaTransportControlsSession,
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
    },
    Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
    core::{Error, HRESULT, HSTRING},
};

const UNKNOWN_SESSION_APP_ID: &str = "windows.unknown-session";

struct ComGuard;

impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: paired with a successful CoInitializeEx on this dedicated worker thread.
        unsafe { CoUninitialize() };
    }
}

fn init_com() -> Result<ComGuard, MediaIssue> {
    // SAFETY: the worker thread has no prior COM apartment and passes null reserved data.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
        .ok()
        .map_err(|_| MediaIssue::Unavailable)?;
    Ok(ComGuard)
}

struct WindowsMediaSource {
    // Fields drop in declaration order: release the WinRT manager before CoUninitialize.
    manager: GlobalSystemMediaTransportControlsSessionManager,
    _com: ComGuard,
}

pub(super) fn create_source() -> Result<Box<dyn MediaSource>, MediaIssue> {
    // Both local and struct field lifetimes end with the manager before the COM guard.
    let _com = init_com()?;
    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .and_then(|operation| operation.join())
        .map_err(|_| MediaIssue::Unavailable)?;
    Ok(Box::new(WindowsMediaSource { manager, _com }))
}

fn is_empty_result(error: &Error) -> bool {
    // windows 0.62 maps a null WinRT interface ABI to Error::empty(), whose code() is HRESULT(0).
    error.code() == HRESULT(0)
}

fn property_text(
    result: windows::core::Result<HSTRING>,
    failure_issue: MediaIssue,
) -> Result<String, MediaIssue> {
    match result {
        Ok(value) => Ok(value.to_string()),
        Err(error) if is_empty_result(&error) => Ok(String::new()),
        Err(_) => Err(failure_issue),
    }
}

fn normalize_app_id(app_id: &str) -> &str {
    if app_id.is_empty() {
        UNKNOWN_SESSION_APP_ID
    } else {
        app_id
    }
}

fn command_matches_session(current_raw_app_id: &str, command_app_id: &str) -> bool {
    let current = normalize_app_id(current_raw_app_id);
    let requested = normalize_app_id(command_app_id);
    // The shared placeholder is not a unique session identity: never use it to blind-control
    // whichever unknown session happens to be current when the command runs.
    requested != UNKNOWN_SESSION_APP_ID && current == requested
}

fn current_session(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
) -> windows::core::Result<Option<GlobalSystemMediaTransportControlsSession>> {
    match manager.GetCurrentSession() {
        Ok(session) => Ok(Some(session)),
        Err(error) if is_empty_result(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

impl MediaSource for WindowsMediaSource {
    fn snapshot(&mut self) -> Result<MediaSnapshot, MediaIssue> {
        let Some(session) = current_session(&self.manager).map_err(|_| MediaIssue::Unavailable)?
        else {
            return Ok(MediaSnapshot {
                track: None,
                issue: None,
            });
        };

        let raw_app_id = property_text(session.SourceAppUserModelId(), MediaIssue::Unavailable)?;
        let app_id = normalize_app_id(&raw_app_id).to_owned();
        let (title, artist) = match session.TryGetMediaPropertiesAsync() {
            Ok(operation) => match operation.join() {
                Ok(properties) => (
                    property_text(properties.Title(), MediaIssue::Unavailable)?,
                    property_text(properties.Artist(), MediaIssue::Unavailable)?,
                ),
                // Sessions can briefly expose no metadata while switching or exiting.
                Err(error) if is_empty_result(&error) => Default::default(),
                Err(_) => return Err(MediaIssue::Unavailable),
            },
            Err(error) if is_empty_result(&error) => Default::default(),
            Err(_) => return Err(MediaIssue::Unavailable),
        };
        let playing = session
            .GetPlaybackInfo()
            .and_then(|info| info.PlaybackStatus())
            .map_err(|_| MediaIssue::Unavailable)?
            == PlaybackStatus::Playing;

        Ok(MediaSnapshot {
            track: Some(TrackInfo {
                app_id,
                title,
                artist,
                playing,
                source_label: "System media".to_owned(),
            }),
            issue: None,
        })
    }

    fn set_playing(&mut self, app_id: &str, playing: bool) -> Result<(), MediaIssue> {
        let session = current_session(&self.manager)
            .map_err(|_| MediaIssue::CommandFailed)?
            .ok_or(MediaIssue::CommandFailed)?;
        let current_app_id =
            property_text(session.SourceAppUserModelId(), MediaIssue::CommandFailed)?;
        if !command_matches_session(&current_app_id, app_id) {
            return Err(MediaIssue::CommandFailed);
        }

        // Invoke on the exact session object whose AUMID was just checked, never on a new current session.
        let operation = if playing {
            session.TryPlayAsync()
        } else {
            session.TryPauseAsync()
        };
        let accepted = operation
            .and_then(|operation| operation.join())
            .map_err(|_| MediaIssue::CommandFailed)?;
        if accepted {
            Ok(())
        } else {
            Err(MediaIssue::CommandFailed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_winrt_error_code_is_zero_only_for_empty_result() {
        assert!(is_empty_result(&Error::empty()));
        assert!(!is_empty_result(&Error::from(HRESULT(
            0x80004005u32 as i32
        ))));
    }

    #[test]
    fn property_text_only_degrades_hresult_zero() {
        assert_eq!(
            property_text(Ok(HSTRING::from("Real title")), MediaIssue::Unavailable),
            Ok("Real title".to_owned())
        );
        assert_eq!(
            property_text(Err(Error::empty()), MediaIssue::Unavailable),
            Ok(String::new())
        );
        assert_eq!(
            property_text(
                Err(Error::from(HRESULT(0x80004005u32 as i32))),
                MediaIssue::Unavailable,
            ),
            Err(MediaIssue::Unavailable)
        );
        assert_eq!(
            property_text(
                Err(Error::from(HRESULT(0x80070005u32 as i32))),
                MediaIssue::CommandFailed,
            ),
            Err(MediaIssue::CommandFailed)
        );
    }

    #[test]
    fn normalize_and_command_matching_cover_empty_and_mismatched_ids() {
        assert_eq!(normalize_app_id(""), UNKNOWN_SESSION_APP_ID);
        assert_eq!(
            normalize_app_id(UNKNOWN_SESSION_APP_ID),
            UNKNOWN_SESSION_APP_ID
        );
        assert_eq!(normalize_app_id("Spotify.exe"), "Spotify.exe");

        assert!(command_matches_session("Spotify.exe", "Spotify.exe"));
        assert!(!command_matches_session("Spotify.exe", "Music.exe"));
        assert!(!command_matches_session("", ""));
        assert!(!command_matches_session("", UNKNOWN_SESSION_APP_ID));
        assert!(!command_matches_session(
            "Spotify.exe",
            UNKNOWN_SESSION_APP_ID
        ));
        assert!(!command_matches_session(
            UNKNOWN_SESSION_APP_ID,
            UNKNOWN_SESSION_APP_ID
        ));
    }
}
