//! The window's title bar merged into the page's top row: the title bar is an overlay with no
//! title, the traffic lights sit in that row, and the page's empty part of the row moves the
//! window and zooms it on a double click, as a native title bar does.
//!
//! The page asks through the guarded route `POST /api/app/window {action}` (no Tauri IPC): the
//! window starts the drag on the main thread, the double click does what the user's macOS
//! setting says, and `fullscreen` puts the window itself in or out of macOS full screen (the
//! page's own full-screen element would drop when a second window opens). The window tells the page about full screen, where the traffic lights are gone,
//! with the `skyde-app-window` DOM event (detail `{fullscreen}`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use objc2_foundation::{NSString, NSUserDefaults};
use serde_json::{Value, json};
use tauri::webview::PageLoadEvent;
use tauri::{
    AppHandle, LogicalPosition, Manager, TitleBarStyle, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};

/// Distance of the traffic lights' left edge from the window's left edge, in points.
const LIGHTS_X: f64 = 18.0;
/// Distance of the traffic lights' vertical centre from the window's top edge: the centre of the
/// page's top row. The title bar is 28 points high and its lights 14, so the inset `y` that
/// `AppKit` is given equals the distance of the lights' centre from the top.
const LIGHTS_CENTRE_Y: f64 = 26.0;
/// Width of the three lights, from the left edge of the first to the right edge of the last
/// (14 points each, 20 apart).
const LIGHTS_WIDTH: f64 = 54.0;

/// Whether the window was last seen in full screen: the page is told when it changes.
static FULLSCREEN: AtomicBool = AtomicBool::new(false);

/// The script that tells the page its window has an overlay title bar: `window.skydeTitleBar` holds
/// the right edge of the traffic lights and the centre line of the row, in CSS pixels from the
/// window's left and top edges.
pub(crate) fn script() -> String {
    format!(
        "window.skydeTitleBar = {{ lightsRight: {}, lightsCentreY: {LIGHTS_CENTRE_Y} }};",
        LIGHTS_X + LIGHTS_WIDTH
    )
}

/// `builder` with the overlay title bar: no title, the traffic lights where the page's top row
/// has room for them.
pub(crate) fn overlay<R: tauri::Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'_, R, M>,
) -> WebviewWindowBuilder<'_, R, M> {
    builder
        .title_bar_style(TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(LogicalPosition::new(LIGHTS_X, LIGHTS_CENTRE_Y))
}

/// Tell the page whether the window is in full screen, when that changed (or `always`).
fn announce_fullscreen(app: &AppHandle, always: bool) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let Ok(fullscreen) = window.is_fullscreen() else {
        return;
    };
    if FULLSCREEN.swap(fullscreen, Ordering::Relaxed) == fullscreen && !always {
        return;
    }
    let detail = json!({ "fullscreen": fullscreen });
    // the page may be gone or reloading: it asks again when it has loaded
    let _ = window.eval(format!(
        "document.dispatchEvent(new CustomEvent(\"skyde-app-window\", {{ detail: {detail} }}));"
    ));
}

/// The handler of the window's events: a resize may be a change of full screen.
pub(crate) fn on_window_event(window: &tauri::Window, event: &WindowEvent) {
    if matches!(event, WindowEvent::Resized(_)) {
        announce_fullscreen(window.app_handle(), false);
    }
}

/// The handler of a page load: a page loaded while in full screen starts without the lights' room.
pub(crate) fn on_page_load(webview: &tauri::Webview, event: &tauri::webview::PageLoadPayload<'_>) {
    if matches!(event.event(), PageLoadEvent::Finished) {
        announce_fullscreen(webview.app_handle(), true);
    }
}

/// What a double click on the title bar does, by the user's macOS setting.
#[derive(Debug, PartialEq, Eq)]
enum DoubleClick {
    /// Zoom the window, or restore it when it is zoomed.
    Zoom,
    Minimize,
    Nothing,
}

impl DoubleClick {
    /// The action of `AppleActionOnDoubleClick`: absent is the system default, Maximize; Fill
    /// (macOS 15 and later) zooms the window too.
    ///
    /// # Errors
    /// The setting holds a value this does not know.
    fn from_setting(setting: Option<&str>) -> Result<Self, String> {
        match setting {
            None | Some("Maximize" | "Fill") => Ok(Self::Zoom),
            Some("Minimize") => Ok(Self::Minimize),
            Some("None") => Ok(Self::Nothing),
            Some(other) => Err(format!(
                "AppleActionOnDoubleClick is {other:?}, which the window does not know"
            )),
        }
    }

    /// The user's setting, read now: it can change while the app runs.
    fn current() -> Result<Self, String> {
        let key = NSString::from_str("AppleActionOnDoubleClick");
        let setting = NSUserDefaults::standardUserDefaults().stringForKey(&key);
        Self::from_setting(setting.map(|value| value.to_string()).as_deref())
    }
}

/// What the page asks the window to do with its title bar.
#[derive(Debug, PartialEq, Eq)]
enum Action {
    Drag,
    DoubleClick,
    /// Put the window in (`true`) or out of full screen.
    Fullscreen(bool),
}

impl Action {
    /// Read the page's `{action: "drag" | "double-click" | "fullscreen", on?}`.
    ///
    /// # Errors
    /// The body has no known `action`, or `fullscreen` comes without a boolean `on`.
    fn parse(body: &Value) -> Result<Self, String> {
        match body["action"].as_str() {
            Some("drag") => Ok(Self::Drag),
            Some("double-click") => Ok(Self::DoubleClick),
            Some("fullscreen") => body["on"]
                .as_bool()
                .map(Self::Fullscreen)
                .ok_or_else(|| "`fullscreen` needs a boolean `on`".to_owned()),
            other => Err(format!(
                "`action` must be \"drag\", \"double-click\" or \"fullscreen\", not {other:?}"
            )),
        }
    }
}

/// Carry out `action` on `window`.
fn perform(window: &WebviewWindow, action: &Action) -> Result<(), String> {
    let done = match action {
        Action::Drag => window.start_dragging(),
        Action::Fullscreen(on) => window.set_fullscreen(*on),
        Action::DoubleClick => match DoubleClick::current()? {
            DoubleClick::Zoom if window.is_maximized().map_err(|e| e.to_string())? => {
                window.unmaximize()
            }
            DoubleClick::Zoom => window.maximize(),
            DoubleClick::Minimize => window.minimize(),
            DoubleClick::Nothing => Ok(()),
        },
    };
    done.map_err(|error| error.to_string())
}

/// `POST /api/app/window {action, on?}`: move the window (`drag`, from the mouse press in
/// progress), do what a double click on a title bar does, or set full screen (`fullscreen`, with
/// `on`); answers 204.
pub(crate) async fn act(
    axum::Extension(window): axum::Extension<Arc<OnceLock<WebviewWindow>>>,
    body: axum::body::Bytes,
) -> Response {
    let action = serde_json::from_slice::<Value>(&body)
        .map_err(|error| error.to_string())
        .and_then(|body| Action::parse(&body));
    let action = match action {
        Ok(action) => action,
        Err(problem) => return (StatusCode::BAD_REQUEST, problem).into_response(),
    };
    let Some(window) = window.get() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "the window is not open yet",
        )
            .into_response();
    };
    match perform(window, &action) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_action_is_read_from_the_body() {
        assert_eq!(Action::parse(&json!({"action": "drag"})), Ok(Action::Drag));
        assert_eq!(
            Action::parse(&json!({"action": "double-click"})),
            Ok(Action::DoubleClick)
        );
    }

    #[test]
    fn fullscreen_is_read_with_its_boolean() {
        assert_eq!(
            Action::parse(&json!({"action": "fullscreen", "on": true})),
            Ok(Action::Fullscreen(true))
        );
        assert_eq!(
            Action::parse(&json!({"action": "fullscreen", "on": false})),
            Ok(Action::Fullscreen(false))
        );
    }

    #[test]
    fn an_unknown_or_missing_action_is_refused() {
        for body in [
            json!({}),
            json!({"action": "close"}),
            json!({"action": 1}),
            json!({"action": "fullscreen"}),
            json!({"action": "fullscreen", "on": "yes"}),
        ] {
            assert!(Action::parse(&body).is_err(), "{body}");
        }
    }

    #[test]
    fn the_double_click_follows_the_macos_setting() {
        let of = |setting| DoubleClick::from_setting(setting);
        assert_eq!(of(None), Ok(DoubleClick::Zoom));
        assert_eq!(of(Some("Maximize")), Ok(DoubleClick::Zoom));
        assert_eq!(of(Some("Fill")), Ok(DoubleClick::Zoom));
        assert_eq!(of(Some("Minimize")), Ok(DoubleClick::Minimize));
        assert_eq!(of(Some("None")), Ok(DoubleClick::Nothing));
        assert!(of(Some("Shrink")).is_err());
    }

    #[test]
    fn the_page_is_told_the_edge_of_the_lights_and_the_centre_of_the_row() {
        assert_eq!(
            script(),
            "window.skydeTitleBar = { lightsRight: 72, lightsCentreY: 26 };"
        );
    }
}
