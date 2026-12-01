//! Starting and finding kernels on the host: checks of the host, its folders, and the kernel
//! processes in their tmux sessions. Everything goes through the session's transport, so it is
//! the same on this Mac and on an SSH host.

use serde_json::Value;
use skyde_core::error::{Error, Result};
use skyde_core::protocol::Target;
use skyde_core::transport::{RUN_TIMEOUT, Transport};

use skyde_core::shell::{host_path, quote};

/// Every tmux session the host creates is named `skyde-<session name>`.
pub const TMUX_PREFIX: &str = "skyde-";
/// The prefix of the tmux sessions an earlier release named; a kernel still running in one is
/// renamed, never abandoned.
const LEGACY_TMUX_PREFIX: &str = "mv-";
/// The Python that writes a kernel's connection file (ports and key) for a given path.
const WRITE_CONNECTION_FILE: &str = "from jupyter_client.connect import write_connection_file \
    as w; import sys; w(sys.argv[1], ip='127.0.0.1')";

/// What the host's folders and Python are, resolved once per connection.
#[derive(Debug, Clone)]
pub struct Facts {
    /// The session's plain name (also its media folder).
    pub session: String,
    /// The tmux session of the python kernel, `skyde-<session>`.
    pub tmux: String,
    /// The session's folder on the host, relative to its home.
    pub dir: String,
    /// The host's Python as one shell word.
    pub python: String,
    /// The outputs folder, absolute.
    pub outputs: String,
    /// The working folder, absolute.
    pub cwd: String,
    /// The deck's env file when the working folder has it.
    pub env_file: Option<String>,
    /// A warning for the status line (a missing env file).
    pub warning: String,
}

/// Rename the host's data folder from an earlier release to its current name when the current one
/// does not exist, in the home folder the transport starts in (the rule of
/// [`skyde_core::legacy::adopt`], run by the host's shell). Returns the old folder's name when
/// both exist and the old one was left, for the user to be told of.
///
/// # Errors
/// The host cannot be asked or the rename failed.
pub async fn adopt_legacy_home(transport: &dyn Transport) -> Result<Option<String>> {
    let command = "if [ -e .mac_visualize ]; then \
        if [ -e .skyde ]; then echo kept; else mv .mac_visualize .skyde && echo moved; fi; fi";
    let output = transport.run(command, None, RUN_TIMEOUT).await?;
    if output.status != 0 {
        return Err(Error::transport(format!(
            "cannot rename ~/.mac_visualize to ~/.skyde on the host: {}",
            output.stderr.trim()
        )));
    }
    Ok((output.stdout.trim() == "kept").then(|| "~/.mac_visualize".to_owned()))
}

/// Rename the host's running tmux sessions of an earlier release for `session` (its kernel and
/// the kernels of other languages) to their current names, so the reconnect finds them and every
/// later command addresses one name. A session whose current name is taken is left alone.
async fn adopt_legacy_tmux(transport: &dyn Transport, session: &str) -> Result<()> {
    let old = quote(&format!("{LEGACY_TMUX_PREFIX}{session}"));
    let command = format!(
        "for t in $(tmux list-sessions -F '#{{session_name}}' 2>/dev/null); do \
         case $t in {old}|{old}-*) n=\"{TMUX_PREFIX}${{t#{LEGACY_TMUX_PREFIX}}}\"; \
         tmux has-session -t \"=$n\" 2>/dev/null || tmux rename-session -t \"=$t\" \"$n\";; \
         esac; done"
    );
    transport.run(&command, None, RUN_TIMEOUT).await?;
    Ok(())
}

/// A tmux target for exactly the session `name` (the `=` stops tmux matching a longer name).
#[must_use]
pub fn tmux_target(name: &str) -> String {
    quote(&format!("={name}"))
}

/// The `Result` of a command that must exit 0: its output, else `message` with the error text.
async fn run_ok(transport: &dyn Transport, command: &str, message: &str) -> Result<String> {
    let output = transport.run(command, None, RUN_TIMEOUT).await?;
    if output.status != 0 {
        return Err(Error::transport(format!(
            "{message}: {}",
            output.stderr.trim()
        )));
    }
    Ok(output.stdout)
}

/// Where an environment's interpreter lives under its top folder, in the order tried: the Unix
/// layout of a venv or conda environment, then the Windows one.
const INTERPRETERS: [&str; 3] = ["bin/python3", "bin/python", "Scripts/python.exe"];

/// The interpreter `python` names on the host. A folder is an environment's top folder (a venv
/// or a conda environment): it resolves to the interpreter inside; anything else is returned as
/// it is (a path or a command name).
///
/// # Errors
/// `python` is a folder that holds none of the interpreters, or the host cannot be asked.
async fn resolve_interpreter(transport: &dyn Transport, python: &str) -> Result<String> {
    let trimmed = python.trim_end_matches('/');
    let folder = if trimmed.is_empty() { python } else { trimmed };
    let script = format!(
        "d={}; [ -d \"$d\" ] || {{ printf %s \"$d\"; exit 0; }}; \
         for r in {}; do if [ -x \"$d/$r\" ]; then printf %s \"$d/$r\"; exit 0; fi; done; exit 3",
        quote(folder),
        INTERPRETERS.join(" ")
    );
    let found = transport.run(&script, None, RUN_TIMEOUT).await?;
    match found.status {
        0 => Ok(found.stdout),
        3 => Err(Error::refused(format!(
            "{python} is a folder with no Python in it (looked for {})",
            INTERPRETERS.join(", ")
        ))),
        status => Err(Error::transport(format!(
            "cannot look for the Python {python} (exit {status}): {}",
            found.stderr.trim()
        ))),
    }
}

/// Check that tmux and the target's Python with ipykernel exist; the interpreter's path. The
/// Python may be an environment's top folder, which resolves to its interpreter, or `~/...`,
/// which is made absolute in the host's home: the command also runs inside tmux, whose server
/// may have started with another `HOME`.
///
/// # Errors
/// tmux is missing, the folder holds no interpreter, or the Python cannot import ipykernel
/// (Python's own last line says why).
pub async fn prepare_host(transport: &dyn Transport, python: &str) -> Result<String> {
    if transport
        .run("command -v tmux", None, RUN_TIMEOUT)
        .await?
        .status
        != 0
    {
        return Err(Error::transport("tmux is not installed on the remote"));
    }
    let absolute = if python == "~" || python.starts_with("~/") {
        let home = run_ok(
            transport,
            "printf %s \"$HOME\"",
            "cannot find the host's home",
        )
        .await?;
        format!("{home}{}", &python[1..])
    } else {
        python.to_owned()
    };
    let interpreter = resolve_interpreter(transport, &absolute).await?;
    let probe = transport
        .run(
            &format!("{} -c 'import ipykernel'", quote(&interpreter)),
            None,
            RUN_TIMEOUT,
        )
        .await?;
    if probe.status != 0 {
        let why = probe
            .stderr
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty());
        return Err(Error::transport(format!(
            "ipykernel is not importable with {interpreter} on the remote: {}",
            why.map_or_else(|| format!("exit {}", probe.status), str::to_owned)
        )));
    }
    Ok(interpreter)
}

/// Create the outputs folder and resolve it and the working folder with `pwd -P` (absolute,
/// symlinks resolved). A missing working folder is an error (the user chose it); a missing env
/// file only becomes a warning, the deck can still run.
///
/// # Errors
/// The outputs folder cannot be created or the working folder does not exist.
pub async fn resolve_folders(
    transport: &dyn Transport,
    target: &Target,
    session: &str,
    python: String,
    outputs_option: Option<&str>,
) -> Result<Facts> {
    let dir = format!(".skyde/{session}");
    let outputs = outputs_option.map_or_else(
        || format!("{dir}/outputs"),
        |own| own.strip_prefix("~/").unwrap_or(own).to_owned(),
    );
    let made = format!("mkdir -p {0} && cd {0} && pwd -P", quote(&outputs));
    let outputs_abs = run_ok(
        transport,
        &made,
        &format!("cannot create the outputs dir {outputs}"),
    )
    .await?;
    let wanted = target.cwd.as_deref().unwrap_or("~");
    let found = transport
        .run(
            &format!("cd {} && pwd -P", host_path(wanted)),
            None,
            RUN_TIMEOUT,
        )
        .await?;
    if found.status != 0 {
        return Err(Error::transport(format!(
            "folder not found on the host: {wanted}"
        )));
    }
    let cwd = found.stdout.trim().to_owned();
    let (env_file, warning) = match target.env_file.as_deref().filter(|name| !name.is_empty()) {
        Some(name) => {
            let test = format!("cd {} && test -f {}", host_path(&cwd), host_path(name));
            if transport.run(&test, None, RUN_TIMEOUT).await?.status == 0 {
                (Some(name.to_owned()), String::new())
            } else {
                (None, format!("env_file not found on the host: {name}"))
            }
        }
        None => (None, String::new()),
    };
    Ok(Facts {
        session: session.to_owned(),
        tmux: format!("{TMUX_PREFIX}{session}"),
        dir,
        python,
        outputs: outputs_abs.trim().to_owned(),
        cwd,
        env_file,
        warning,
    })
}

/// End the host's tmux session `name`; nothing happens when it does not exist.
pub async fn kill_tmux(transport: &dyn Transport, name: &str) {
    // a session that is already gone is the wanted end state
    let _ = transport
        .run(
            &format!("tmux kill-session -t {}", tmux_target(name)),
            None,
            RUN_TIMEOUT,
        )
        .await;
}

/// The connection info of the python kernel and whether it was just started: a tmux session of
/// ours with a readable `kernel.json` is adopted (unless `fresh`), else any leftover is killed
/// and a new ipykernel starts in tmux.
///
/// # Errors
/// The kernel cannot be started or its connection file is not JSON.
pub async fn kernel_info(
    transport: &dyn Transport,
    facts: &Facts,
    fresh: bool,
) -> Result<(Value, bool)> {
    adopt_legacy_tmux(transport, &facts.session).await?;
    let name = tmux_target(&facts.tmux);
    let file = quote(&format!("{}/kernel.json", facts.dir));
    if !fresh
        && transport
            .run(&format!("tmux has-session -t {name}"), None, RUN_TIMEOUT)
            .await?
            .status
            == 0
    {
        let read = transport
            .run(&format!("cat {file}"), None, RUN_TIMEOUT)
            .await?;
        if read.status == 0 {
            return Ok((parse_info(&read.stdout)?, false));
        }
    }
    kill_tmux(transport, &facts.tmux).await;
    let launch = format!(
        "env SKYDE_OUTPUTS={} {} -m ipykernel_launcher -f {file}",
        quote(&facts.outputs),
        facts.python
    );
    let command = format!(
        "mkdir -p {dir} && rm -f {file} && {py} -c {write} {file} && tmux new-session -d -s {tmux} {launch} && cat {file}",
        dir = quote(&facts.dir),
        py = facts.python,
        write = quote(WRITE_CONNECTION_FILE),
        tmux = quote(&facts.tmux),
        launch = quote(&launch),
    );
    let started = run_ok(transport, &command, "cannot start the kernel").await?;
    Ok((parse_info(&started)?, true))
}

/// The kernel connection file's JSON.
fn parse_info(text: &str) -> Result<Value> {
    serde_json::from_str(text).map_err(|e| Error::transport(format!("unreadable kernel file: {e}")))
}

/// Start the kernel of another language from the host's kernelspecs, in its own tmux session;
/// its connection info.
///
/// # Errors
/// No kernelspec names `lang`, or the kernel cannot start.
pub async fn start_language(transport: &dyn Transport, facts: &Facts, lang: &str) -> Result<Value> {
    let listing = transport
        .run(
            &format!(
                "{} -m jupyter_client.kernelspecapp list --json",
                facts.python
            ),
            None,
            RUN_TIMEOUT,
        )
        .await?;
    let specs: Value = if listing.status == 0 {
        serde_json::from_str(&listing.stdout).unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let spec = specs["kernelspecs"].as_object().and_then(|all| {
        all.iter().find_map(|(name, info)| {
            let language = info["spec"]["language"]
                .as_str()
                .unwrap_or("")
                .to_lowercase();
            (name.to_lowercase() == lang || language == lang).then(|| info["spec"].clone())
        })
    });
    let Some(spec) = spec else {
        return Err(Error::refused(format!(
            "no kernelspec for '{lang}' on the host (see `jupyter kernelspec list`)"
        )));
    };
    let file_name = format!("{}/kernel-{lang}.json", facts.dir);
    let environment = spec["env"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, value)| quote(&format!("{key}={}", value.as_str().unwrap_or(""))));
    let arguments = spec["argv"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|arg| quote(&arg.replace("{connection_file}", &file_name)));
    let launch = std::iter::once("env".to_owned())
        .chain(environment)
        .chain(arguments)
        .collect::<Vec<_>>()
        .join(" ");
    let (file, tmux) = (quote(&file_name), format!("{}-{lang}", facts.tmux));
    kill_tmux(transport, &tmux).await;
    let command = format!(
        "rm -f {file} && {py} -c {write} {file} && tmux new-session -d -s {name} -c {cwd} {launch} && cat {file}",
        py = facts.python,
        write = quote(WRITE_CONNECTION_FILE),
        name = quote(&tmux),
        cwd = quote(&facts.cwd),
        launch = quote(&launch),
    );
    let started = run_ok(
        transport,
        &command,
        &format!("cannot start the {lang} kernel"),
    )
    .await?;
    parse_info(&started)
}
