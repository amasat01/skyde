//! The window's menu bar: the app menu, File, Edit, View and Window.
//!
//! File mirrors the backstage page list the page reports to `POST /api/app/menu`, so a page a
//! plugin adds shows up here without this module naming it. Choosing an entry sends the page a
//! DOM event (`skyde-app-menu`, evaluated in the page: no Tauri IPC is open to it); the three folder
//! and file entries first run the native open panel and send the chosen path. The panels run on
//! the main thread, where the menu events arrive.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use objc2::MainThreadMarker;
use serde_json::{Value, json};
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu, SubmenuBuilder};
use tauri::{AppHandle, Manager, Wry};

use crate::panel::{Kind, Pick, pick};

/// The id prefix of an item that opens a backstage page; the rest is the page's name.
const PAGE_PREFIX: &str = "page:";
const OPEN: &str = "open";
const OPEN_WORKSPACE: &str = "open-workspace";
const NEW_WORKSPACE: &str = "new-workspace";
const OPEN_BUNDLE: &str = "open-bundle";
const TEXT_SWITCH: &str = "text-switch";
/// The backstage page the app menu's Settings item opens.
const SETTINGS_PAGE: &str = "settings";

/// One entry of the backstage's page list, as the page reports it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct PageEntry {
    name: String,
    label: String,
    /// False while the page's entry is hidden in the backstage (Versions before a workspace).
    enabled: bool,
}

impl PageEntry {
    /// Read the page's report `{pages: [{name, label, enabled?}]}`; `enabled` defaults to true.
    ///
    /// # Errors
    /// The body has no `pages` list, or an entry has no name or no label.
    pub(crate) fn parse_list(body: &Value) -> Result<Vec<Self>, String> {
        let pages = body["pages"]
            .as_array()
            .ok_or("the report needs a `pages` list")?;
        pages.iter().map(Self::parse).collect()
    }

    fn parse(entry: &Value) -> Result<Self, String> {
        let text = |key: &str| {
            entry[key]
                .as_str()
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| format!("a page entry needs a non-empty `{key}`: {entry}"))
        };
        Ok(Self {
            name: text("name")?,
            label: text("label")?,
            enabled: entry["enabled"].as_bool().unwrap_or(true),
        })
    }
}

/// One line of the File menu.
#[derive(Debug, PartialEq, Eq)]
enum FileItem {
    Action {
        id: String,
        label: String,
        enabled: bool,
        accelerator: Option<&'static str>,
    },
    Separator,
}

/// The File menu for `pages`: one item per page in the page's order (a hidden page's item is
/// disabled), then the items that ask for a path with the native panel.
fn file_items(pages: &[PageEntry]) -> Vec<FileItem> {
    let action = |id: String, label: &str, enabled: bool| FileItem::Action {
        id,
        // `&` marks a mnemonic in menu text; `&&` is the letter itself
        label: label.replace('&', "&&"),
        enabled,
        accelerator: None,
    };
    let mut items: Vec<FileItem> = pages
        .iter()
        .map(|page| {
            action(
                format!("{PAGE_PREFIX}{}", page.name),
                &page.label,
                page.enabled,
            )
        })
        .collect();
    items.push(FileItem::Separator);
    items.push(FileItem::Action {
        id: OPEN.into(),
        label: "Open…".into(),
        enabled: true,
        accelerator: Some("CmdOrCtrl+O"),
    });
    items.push(action(
        OPEN_WORKSPACE.into(),
        "Open Workspace Folder…",
        true,
    ));
    items.push(action(NEW_WORKSPACE.into(), "New Workspace Folder…", true));
    items.push(action(OPEN_BUNDLE.into(), "Open Workspace Bundle…", true));
    items
}

/// What a chosen menu item asks for.
#[derive(Debug, PartialEq, Eq)]
enum Choice {
    Page(String),
    Open,
    OpenWorkspace,
    NewWorkspace,
    OpenBundle,
    /// View: the open view and the text of its file, one for the other.
    TextSwitch,
}

impl Choice {
    /// The choice behind a menu item id; none for ids of the predefined items.
    fn from_id(id: &str) -> Option<Self> {
        match id {
            OPEN => Some(Self::Open),
            OPEN_WORKSPACE => Some(Self::OpenWorkspace),
            NEW_WORKSPACE => Some(Self::NewWorkspace),
            OPEN_BUNDLE => Some(Self::OpenBundle),
            TEXT_SWITCH => Some(Self::TextSwitch),
            _ => id
                .strip_prefix(PAGE_PREFIX)
                .map(|name| Self::Page(name.to_owned())),
        }
    }
}

/// What the page is told: the detail of its `skyde-app-menu` event.
#[derive(Debug, PartialEq, Eq)]
enum Told {
    Page(String),
    /// A deck file picked with Open….
    Deck(String),
    /// A folder picked with Open…: a workspace or not, the host decides.
    Folder(String),
    Open(String),
    New(String),
    TextSwitch,
    Bundle {
        bundle: String,
        path: String,
    },
}

impl Told {
    /// The script that dispatches the event in the page. The detail is JSON, which is also a
    /// JavaScript literal, so a name or path cannot end the string it sits in.
    fn script(&self) -> String {
        let detail = match self {
            Self::Page(name) => json!({"action": "page", "name": name}),
            Self::Deck(path) => json!({"action": "deck", "path": path}),
            Self::Folder(path) => json!({"action": "folder", "path": path}),
            Self::Open(path) => json!({"action": "open", "path": path}),
            Self::New(path) => json!({"action": "new", "path": path}),
            Self::TextSwitch => json!({"action": "text"}),
            Self::Bundle { bundle, path } => {
                json!({"action": "bundle", "bundle": bundle, "path": path})
            }
        };
        format!(
            "document.dispatchEvent(new CustomEvent(\"skyde-app-menu\", {{ detail: {detail} }}));"
        )
    }
}

/// What to tell the page for `choice`, after the panels it needs; none when one is cancelled.
fn told(choice: Choice, mtm: MainThreadMarker) -> Option<Told> {
    match choice {
        Choice::Page(name) => Some(Told::Page(name)),
        Choice::TextSwitch => Some(Told::TextSwitch),
        Choice::Open => {
            let request = Pick::new(Kind::Either, "Choose a deck (.md) or a folder").only("md");
            let path = pick(mtm, &request)?;
            Some(if Path::new(&path).is_dir() {
                Told::Folder(path)
            } else {
                Told::Deck(path)
            })
        }
        Choice::OpenWorkspace => {
            pick(mtm, &Pick::new(Kind::Folder, "Open a workspace folder")).map(Told::Open)
        }
        Choice::NewWorkspace => pick(
            mtm,
            &Pick::new(Kind::Folder, "Choose the folder of the new workspace"),
        )
        .map(Told::New),
        Choice::OpenBundle => {
            let bundle = pick(
                mtm,
                &Pick::new(Kind::File, "Choose a workspace bundle (.skydebundle)"),
            )?;
            let path = pick(
                mtm,
                &Pick::new(Kind::Folder, "Choose the folder to open the bundle into"),
            )?;
            Some(Told::Bundle { bundle, path })
        }
    }
}

/// The handler of every menu item: the page-opening and path-asking items of File. The
/// predefined items (copy, quit, ...) are `AppKit`'s own and have no choice.
pub(crate) fn on_event(app: &AppHandle, event: &MenuEvent) {
    let Some(choice) = Choice::from_id(event.id().as_ref()) else {
        return;
    };
    let (Some(window), Some(mtm)) = (app.get_webview_window("main"), MainThreadMarker::new())
    else {
        return;
    };
    if let Some(told) = told(choice, mtm)
        && let Err(error) = window.eval(told.script())
    {
        eprintln!("skyde-host: the menu could not reach the page: {error}");
    }
}

/// The menu bar with File built for `pages`.
fn build(app: &AppHandle, pages: &[PageEntry]) -> tauri::Result<Menu<Wry>> {
    let settings = MenuItem::with_id(
        app,
        format!("{PAGE_PREFIX}{SETTINGS_PAGE}"),
        "Settings…",
        true,
        Some("CmdOrCtrl+,"),
    )?;
    let app_menu = SubmenuBuilder::new(app, "SkyDE")
        .about(None)
        .separator()
        .item(&settings)
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .quit()
        .build()?;
    let file = Submenu::new(app, "File", true)?;
    for item in file_items(pages) {
        match item {
            FileItem::Action {
                id,
                label,
                enabled,
                accelerator,
            } => {
                file.append(&MenuItem::with_id(app, id, label, enabled, accelerator)?)?;
            }
            FileItem::Separator => file.append(&PredefinedMenuItem::separator(app)?)?,
        }
    }
    // without these the shortcuts do not reach the web view's text fields
    let edit = SubmenuBuilder::new(app, "Edit")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;
    // the menu owns Option+Cmd+U, so the page is told by the item (the key never reaches it)
    let text_switch = MenuItem::with_id(
        app,
        TEXT_SWITCH,
        "Show as Text / Show in its View",
        true,
        Some("Alt+CmdOrCtrl+U"),
    )?;
    // Enter Full Screen (Ctrl+Cmd+F): the window's own full screen, which a show also uses, so
    // leaving it this way ends the show as the green button does
    let view = SubmenuBuilder::new(app, "View")
        .item(&text_switch)
        .separator()
        .fullscreen()
        .build()?;
    let window = SubmenuBuilder::new(app, "Window")
        .minimize()
        .maximize()
        .build()?;
    Menu::with_items(app, &[&app_menu, &file, &edit, &view, &window])
}

/// Put the menu bar in place with an empty page list, until the page reports its own.
///
/// # Errors
/// The menu cannot be built or set.
pub(crate) fn install(app: &AppHandle) -> tauri::Result<()> {
    app.set_menu(build(app, &[])?)?;
    Ok(())
}

/// `POST /api/app/menu {pages: [{name, label, enabled?}]}`: replace the File menu's page items by
/// the backstage's page list; answers 204.
pub(crate) async fn set_pages(
    axum::Extension(handle): axum::Extension<Arc<OnceLock<AppHandle>>>,
    body: axum::body::Bytes,
) -> Response {
    let pages = serde_json::from_slice::<Value>(&body)
        .map_err(|error| error.to_string())
        .and_then(|body| PageEntry::parse_list(&body));
    let pages = match pages {
        Ok(pages) => pages,
        Err(problem) => return (StatusCode::BAD_REQUEST, problem).into_response(),
    };
    let Some(app) = handle.get() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "the window is not open yet",
        )
            .into_response();
    };
    match build(app, &pages).and_then(|menu| app.set_menu(menu)) {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, label: &str, enabled: bool) -> PageEntry {
        PageEntry {
            name: name.into(),
            label: label.into(),
            enabled,
        }
    }

    fn action(id: &str, label: &str, enabled: bool) -> FileItem {
        FileItem::Action {
            id: id.into(),
            label: label.into(),
            enabled,
            accelerator: None,
        }
    }

    #[test]
    fn file_lists_the_pages_in_order_then_the_path_items() {
        let items = file_items(&[
            entry("workspace", "Workspace", true),
            entry("versions", "Versions", false),
            entry("echo.page", "Echo & more", true),
        ]);
        assert_eq!(
            items,
            vec![
                action("page:workspace", "Workspace", true),
                action("page:versions", "Versions", false),
                action("page:echo.page", "Echo && more", true),
                FileItem::Separator,
                FileItem::Action {
                    id: "open".into(),
                    label: "Open…".into(),
                    enabled: true,
                    accelerator: Some("CmdOrCtrl+O"),
                },
                action("open-workspace", "Open Workspace Folder…", true),
                action("new-workspace", "New Workspace Folder…", true),
                action("open-bundle", "Open Workspace Bundle…", true),
            ]
        );
    }

    #[test]
    fn file_without_pages_keeps_the_path_items() {
        assert_eq!(file_items(&[]).len(), 5);
    }

    #[test]
    fn a_report_is_read_with_enabled_defaulting_to_true() {
        let body = json!({"pages": [
            {"name": "workspace", "label": "Workspace"},
            {"name": "versions", "label": "Versions", "enabled": false},
        ]});
        assert_eq!(
            PageEntry::parse_list(&body),
            Ok(vec![
                entry("workspace", "Workspace", true),
                entry("versions", "Versions", false),
            ])
        );
    }

    #[test]
    fn a_report_without_a_page_list_or_with_a_nameless_entry_is_refused() {
        for body in [
            json!({}),
            json!({"pages": "workspace"}),
            json!({"pages": [{"label": "Workspace"}]}),
            json!({"pages": [{"name": "", "label": "Workspace"}]}),
            json!({"pages": [{"name": "workspace"}]}),
        ] {
            assert!(PageEntry::parse_list(&body).is_err(), "{body}");
        }
    }

    #[test]
    fn menu_ids_map_to_choices() {
        assert_eq!(Choice::from_id("open"), Some(Choice::Open));
        assert_eq!(
            Choice::from_id("open-workspace"),
            Some(Choice::OpenWorkspace)
        );
        assert_eq!(Choice::from_id("new-workspace"), Some(Choice::NewWorkspace));
        assert_eq!(Choice::from_id("open-bundle"), Some(Choice::OpenBundle));
        assert_eq!(Choice::from_id("text-switch"), Some(Choice::TextSwitch));
        assert_eq!(
            Choice::from_id("page:echo.page"),
            Some(Choice::Page("echo.page".into()))
        );
        assert_eq!(Choice::from_id("quit"), None);
    }

    #[test]
    fn the_event_script_carries_a_hostile_name_as_a_string() {
        let script = Told::Page("a\"); alert(1); (\"".into()).script();
        assert!(
            script.contains(r#""name":"a\"); alert(1); (\"""#),
            "{script}"
        );
        assert!(script.starts_with("document.dispatchEvent(new CustomEvent(\"skyde-app-menu\""));
    }

    #[test]
    fn the_event_detail_names_its_action_and_paths() {
        let detail = |told: &Told| {
            let script = told.script();
            let start = script.find("detail: ").unwrap() + "detail: ".len();
            let end = script.rfind(" })").unwrap();
            serde_json::from_str::<Value>(&script[start..end]).unwrap()
        };
        assert_eq!(
            detail(&Told::Open("/a".into())),
            json!({"action": "open", "path": "/a"})
        );
        assert_eq!(detail(&Told::TextSwitch), json!({"action": "text"}));
        assert_eq!(
            detail(&Told::Deck("/a.md".into())),
            json!({"action": "deck", "path": "/a.md"})
        );
        assert_eq!(
            detail(&Told::Folder("/f".into())),
            json!({"action": "folder", "path": "/f"})
        );
        assert_eq!(
            detail(&Told::New("/b".into())),
            json!({"action": "new", "path": "/b"})
        );
        assert_eq!(
            detail(&Told::Bundle {
                bundle: "/c.skydebundle".into(),
                path: "/d".into()
            }),
            json!({"action": "bundle", "bundle": "/c.skydebundle", "path": "/d"})
        );
    }
}
