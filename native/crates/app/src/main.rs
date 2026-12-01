//! `skyde-host`: the `SkyDE` host. It wires the parts, serves the page on loopback and prints
//! the page's URL. With `--no-browser` it stays headless; without it the host runs inside this
//! process around a Tauri window on that URL, and closing the window stops the host.
//!
//! Its command line is the host contract the test harness drives:
//! `skyde-host [--port N] [--no-browser] [--share-bind ADDR] [--appearance system|off]
//! [--plugins DIR] [--python PATH] [--frontend DIR] [deck]`.

#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "setting the Dock icon is an AppKit call the bindings mark unsafe"
)]
mod dock;
#[cfg(target_os = "macos")]
mod fonts;
#[allow(
    unsafe_code,
    reason = "setting PATH is unsafe in edition 2024; it is done before any thread exists"
)]
mod loginpath;
#[cfg(target_os = "macos")]
mod menu;
mod migrate;
#[cfg(target_os = "macos")]
mod pagelog;
#[cfg(target_os = "macos")]
mod panel;
mod paper;
#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "the print operation is AppKit: each call is an unsafe FFI call"
)]
mod print;
#[cfg(target_os = "macos")]
mod saving;
#[cfg(target_os = "macos")]
mod titlebar;
mod window;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::json;
use skyde_core::{Config, Host, Registry};
use skyde_kernel::runcheck::{self, CellPlan};

/// The plugin service halves this app carries linked in, by the name their manifests give
/// (`service.linked`); they run inside the app, so the app needs no interpreter of its own.
const LINKED: skyde_platform::Linked = &[
    ("graph", skyde_graph_service::linked),
    ("slides", skyde_slides_service::linked),
];

/// The help of `skyde-host --help`.
const HELP: &str = "usage: skyde-host [--port N] [--no-browser] [--share-bind ADDR]\n\
    [--appearance system|off] [--plugins DIR] [--python PATH] [--frontend DIR] [--into DIR] [deck]\n\n\
deck: a deck file, a workspace folder, or a .skydebundle file with --into DIR (the new workspace's\n\
folder: the bundle opens as a new workspace there).\n\
sub-command: `run-check <deck>` runs every cell headlessly (skyde-host run-check --help for its\n\
options).\n";

fn main() -> ExitCode {
    // first, while this is the only thread: kernels and terminals find the user's own tools
    let path_notice = loginpath::adopt();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("skyde-host: cannot start the runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    let options = match parse(args.into_iter()) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("skyde-host: {error}");
            return ExitCode::FAILURE;
        }
    };
    // before anything reads the new paths, and before the webview opens its storage
    let mut notices = match std::env::var_os("HOME") {
        Some(home) if !options.help => migrate::adopt_folders(Path::new(&home)),
        _ => Vec::new(),
    };
    notices.extend(path_notice);
    if let Some(rest) = options.run_check {
        return runtime.block_on(run_check(rest.into_iter(), options.config));
    }
    if options.help {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let config = match runtime.block_on(open_start_bundle(options.config, options.into)) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("skyde-host: {error}");
            return ExitCode::FAILURE;
        }
    };
    match run(&runtime, options.port, config, notices) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("skyde-host: {error}");
            ExitCode::FAILURE
        }
    }
}

/// A `.skydebundle` deck becomes a new workspace in the `--into` folder, which the host then opens;
/// any other deck is left as given. Refused: a bundle without `--into`, `--into` without a bundle.
async fn open_start_bundle(mut config: Config, into: Option<String>) -> Result<Config, String> {
    let bundle = config
        .deck
        .as_ref()
        .filter(|deck| {
            deck.to_string_lossy()
                .ends_with(skyde_files::BUNDLE_EXTENSION)
        })
        .map(|deck| deck.to_string_lossy().into_owned());
    match (bundle, into) {
        (None, None) => Ok(config),
        (None, Some(_)) => {
            Err("--into names the folder a .skydebundle file opens into: give one".into())
        }
        (Some(_), None) => {
            Err("a bundle becomes a new workspace: name its folder with --into".into())
        }
        (Some(bundle), Some(folder)) => {
            let opened = skyde_files::open_bundle_into(&config, &bundle, &folder).await;
            config.deck = Some(opened.map_err(|error| error.to_string())?);
            Ok(config)
        }
    }
}

/// `skyde-host run-check`: its help, or the run of every cell of the document with the host's
/// `config` (the options given before the sub-command).
async fn run_check(args: impl Iterator<Item = String>, config: Config) -> ExitCode {
    match skyde_kernel::runcheck::parse(args) {
        Ok(skyde_kernel::runcheck::Parsed::Help) => {
            print!("{}", skyde_kernel::runcheck::HELP);
            ExitCode::SUCCESS
        }
        Ok(skyde_kernel::runcheck::Parsed::Run(args)) => {
            if check_document(&args, config).await {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(problem) => {
            eprintln!("skyde-host run-check: {problem}");
            ExitCode::from(2)
        }
    }
}

/// Ask the plugin that owns the document for its cells, run them headlessly on the target, print
/// the table and, with `--save`, write the outputs into the document's sidecar; true when every
/// cell passed.
async fn check_document(args: &skyde_kernel::runcheck::Args, mut config: Config) -> bool {
    config.open_window = false; // headless: no page is served
    let mut registry = Registry::default();
    skyde_ssh::register(&mut registry, &config);
    skyde_platform::register(&mut registry, &config, LINKED);
    let host = Host::new(config, registry);
    let deck = std::fs::canonicalize(&args.deck).unwrap_or_else(|_| args.deck.clone());
    let folder = deck.parent().map(Path::to_path_buf).unwrap_or_default();
    host.opened
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .root = Some(folder);
    let passed = match cells_of(&host, &deck).await {
        Err(error) => {
            println!("cannot read the cells: {error}");
            false
        }
        Ok((cells, outputs)) => run_cells(&host, args, &cells, &outputs).await,
    };
    host.shutdown().await; // the plugin's service half ends with the host
    passed
}

/// The document's cells and the path of its outputs sidecar, as its plugin lists them.
async fn cells_of(host: &Host, deck: &Path) -> skyde_core::error::Result<(Vec<CellPlan>, PathBuf)> {
    let plugins = host
        .plugins
        .get()
        .ok_or_else(|| skyde_core::Error::refused("no plugins are available"))?;
    let name = deck
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let owner = plugins.owner(&deck.to_string_lossy()).ok_or_else(|| {
        skyde_core::Error::refused(format!("{name}: no plugin reads this kind of file"))
    })?;
    let plan = plugins.call(&owner, "cells", json!({"path": name})).await?;
    let cells = plan["cells"].as_array().into_iter().flatten();
    let cells = cells
        .map(|cell| CellPlan {
            id: cell["id"].as_str().unwrap_or_default().to_owned(),
            code: cell["code"].as_str().unwrap_or_default().to_owned(),
            timeout: cell["timeout"].as_f64(),
            lang: cell["lang"].as_str().map(str::to_owned),
        })
        .collect();
    let outputs = PathBuf::from(plan["outputs"].as_str().unwrap_or_default());
    Ok((cells, outputs))
}

/// Run `cells` on the target of `args`, print the table and save the outputs when asked; true
/// when every cell passed.
async fn run_cells(
    host: &Arc<Host>,
    args: &skyde_kernel::runcheck::Args,
    cells: &[CellPlan],
    outputs: &Path,
) -> bool {
    // a local kernel defaults to the app's own Python, as the cells of a deck expect
    let target = runcheck::target_of(args, &host.config.python);
    let (rows, events) = match runcheck::execute_cells(host, target, cells).await {
        Ok(ran) => ran,
        Err(error) => {
            println!("cannot connect: {error}");
            return false;
        }
    };
    let failed = runcheck::print_table(&rows, &mut |line| println!("{line}"));
    if args.save {
        let text = runcheck::sidecar(&events).to_string();
        if let Err(error) = std::fs::write(outputs, text) {
            println!("cannot save the outputs: {}: {error}", outputs.display());
            return false;
        }
    }
    failed == 0
}

/// The command line, parsed: the listening port and the start-up configuration.
struct Options {
    port: u16,
    config: Config,
    /// `--help` was given.
    help: bool,
    /// The arguments after a `run-check` word: the sub-command runs instead of the host.
    run_check: Option<Vec<String>>,
    /// `--into DIR`: the folder a `.skydebundle` deck opens into as a new workspace.
    into: Option<String>,
}

/// The page and plugin folders of an app bundle, when `exe` runs from one: the bundle keeps them
/// in `Contents/Resources`, beside the `Contents/MacOS` folder of the executable. `None` for a
/// run from the repository, which reads the working folder's `frontend/` and `plugins/`.
fn bundled_folders(exe: &Path) -> Option<(PathBuf, PathBuf)> {
    let resources = exe.parent()?.with_file_name("Resources");
    resources
        .join("frontend")
        .is_dir()
        .then(|| (resources.join("frontend"), resources.join("plugins")))
}

/// Parse the command line (`args` without the program name) into `Options`.
fn parse(mut args: impl Iterator<Item = String>) -> std::io::Result<Options> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let (mut port, mut help) = (0u16, false);
    let (frontend, plugins) = std::env::current_exe()
        .ok()
        .and_then(|exe| bundled_folders(&exe))
        .unwrap_or_else(|| (PathBuf::from("frontend"), PathBuf::from("plugins")));
    let mut config = Config {
        frontend,
        token: Config::new_token()?,
        state_dir: home.join(".cache/skyde"),
        deck: None,
        plugins,
        share_bind: None,
        appearance: true,
        open_window: true,
        python: "python3".into(),
    };
    let mut into = None;
    while let Some(arg) = args.next() {
        if arg == "--no-browser" {
            config.open_window = false;
            continue;
        }
        if arg == "--help" || arg == "-h" {
            help = true;
            continue;
        }
        if arg == "run-check" && config.deck.is_none() {
            // host options may come first (`skyde-host --python PATH run-check deck`)
            let rest = args.collect();
            return Ok(Options {
                port,
                config,
                help,
                run_check: Some(rest),
                into,
            });
        }
        if !arg.starts_with("--") {
            config.deck = Some(PathBuf::from(arg));
            continue;
        }
        let value = args.next().ok_or_else(|| usage(&arg))?;
        match arg.as_str() {
            "--port" => port = value.parse().map_err(|_| usage(&arg))?,
            "--frontend" => config.frontend = PathBuf::from(value),
            "--plugins" => config.plugins = PathBuf::from(value),
            "--python" => config.python = value,
            "--into" => into = Some(value),
            "--share-bind" => config.share_bind = Some(value.parse().map_err(|_| usage(&arg))?),
            "--appearance" => {
                config.appearance = match value.as_str() {
                    "system" => true,
                    "off" => false,
                    _ => return Err(usage(&arg)),
                }
            }
            _ => return Err(usage(&arg)),
        }
    }
    Ok(Options {
        port,
        config,
        help,
        run_check: None,
        into,
    })
}

/// Register the parts, print the page's URL and serve until Ctrl-C (SIGINT) or, with a window,
/// until the window is closed. `notices` are told to the first page that connects.
fn run(
    runtime: &tokio::runtime::Runtime,
    port: u16,
    config: Config,
    notices: Vec<String>,
) -> std::io::Result<()> {
    let mut registry = Registry::default();
    let pending = Mutex::new(notices);
    registry.on_page_open(Arc::new(move |host, _page| {
        let told = std::mem::take(&mut *pending.lock().unwrap_or_else(PoisonError::into_inner));
        for msg in told {
            host.emit(&json!({"ev": "error", "msg": msg, "op": null}));
        }
    }));
    skyde_ssh::register(&mut registry, &config);
    skyde_kernel::register(&mut registry, &config);
    skyde_files::register(&mut registry, &config);
    skyde_platform::register(&mut registry, &config, LINKED);
    skyde_web::register(&mut registry, &config);
    let shell = config
        .open_window
        .then(|| window::Shell::new(&mut registry));
    let listener = runtime.block_on(tokio::net::TcpListener::bind(("127.0.0.1", port)))?;
    let url = format!("http://{}/?token={}", listener.local_addr()?, config.token);
    println!("{url}");
    let _inside = runtime.enter(); // the parts' start hooks may spawn tasks
    let host = Host::new(config, registry);
    let (close, closed) = tokio::sync::oneshot::channel::<()>();
    let stop = async move {
        tokio::select! {
            // Ctrl-C failing to install leaves only a kill to stop the host: still a valid stop
            _ = tokio::signal::ctrl_c() => {}
            _ = closed => {}
        }
    };
    let serving = runtime.spawn(skyde_core::server::serve(host, listener, stop));
    let Some(shell) = shell else {
        return flatten(runtime.block_on(serving));
    };
    let exiting = shell.clone();
    // a stop by signal ends the window's event loop too
    let watching = runtime.spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        exiting.exit();
    });
    let opened = shell.run(&url);
    watching.abort();
    // the window is closed (or never opened): stop the host and wait for its clean shutdown
    let _ = close.send(());
    let served = flatten(runtime.block_on(serving));
    opened
        .map(|_| ())
        .map_err(std::io::Error::other)
        .and(served)
}

/// The result of the serving task: its own, or the way the task itself failed.
fn flatten(joined: Result<std::io::Result<()>, tokio::task::JoinError>) -> std::io::Result<()> {
    joined.map_err(std::io::Error::other)?
}

/// The error for a bad or incomplete argument `arg`, with the usage line.
fn usage(arg: &str) -> std::io::Error {
    std::io::Error::other(format!(
        "bad argument {arg}: usage skyde-host [--port N] [--no-browser] [--share-bind ADDR] \
         [--appearance system|off] [--plugins DIR] [--python PATH] [--frontend DIR] [--into DIR] [deck]"
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::{bundled_folders, parse};

    fn args(line: &str) -> impl Iterator<Item = String> {
        line.split_whitespace()
            .map(String::from)
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn a_bundled_app_reads_its_page_and_plugins_from_its_resources() {
        let dir = tempfile::tempdir().unwrap();
        let contents = dir.path().join("SkyDE.app/Contents");
        std::fs::create_dir_all(contents.join("MacOS")).unwrap();
        let exe = contents.join("MacOS/skyde-host");
        assert_eq!(bundled_folders(&exe), None); // no Resources/frontend: not a bundle
        std::fs::create_dir_all(contents.join("Resources/frontend")).unwrap();
        let (frontend, plugins) = bundled_folders(&exe).unwrap();
        assert_eq!(frontend, contents.join("Resources/frontend"));
        assert_eq!(plugins, contents.join("Resources/plugins"));
    }

    #[test]
    fn the_harness_command_line_sets_every_option() {
        let options = parse(args(
            "--port 0 --no-browser --share-bind 127.0.0.1 --appearance off --plugins p \
             --python /v/py talk.md",
        ))
        .unwrap();
        let config = options.config;
        assert_eq!(options.port, 0);
        assert!(!config.open_window && !config.appearance);
        assert_eq!(config.share_bind, Some("127.0.0.1".parse().unwrap()));
        assert_eq!(config.plugins.to_str(), Some("p"));
        assert_eq!(config.python, "/v/py");
        assert_eq!(config.deck.unwrap().to_str(), Some("talk.md"));
    }

    #[test]
    fn host_options_before_run_check_reach_the_sub_command() {
        let options = parse(args("--python /v/py run-check d.md --save")).unwrap();
        assert_eq!(options.config.python, "/v/py");
        assert_eq!(options.run_check.unwrap(), ["d.md", "--save"]);
        assert!(parse(args("talk.md")).unwrap().run_check.is_none());
    }

    #[test]
    fn no_options_open_the_window_and_read_the_appearance() {
        let config = parse(args("")).unwrap().config;
        assert!(config.open_window && config.appearance && config.deck.is_none());
    }

    #[test]
    fn an_unknown_option_a_missing_value_or_a_bad_value_is_refused_by_name() {
        for line in [
            "--colour red",
            "--port",
            "--port x",
            "--appearance dim",
            "--share-bind lan",
        ] {
            let error = parse(args(line)).err().unwrap().to_string();
            assert!(error.starts_with("bad argument --"), "{line}: {error}");
        }
    }
}
