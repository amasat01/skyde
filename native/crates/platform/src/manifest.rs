//! The shape check of a plugin manifest (contract 1, docs/PLUGINS.md).
//!
//! Only the shape is checked here; the condition strings of `when` and `enable` are parsed by
//! the page. A refusal names the plugin folder and the member, in the words the Python host
//! used, so a plugin author reads one message on either host.

use serde_json::{Map, Value};

use crate::pyrepr::{repr, repr_str};

const CONTRACT: f64 = 1.0;
const ID_PATTERN: &str = "[a-z][a-z0-9]{1,15}";
const SLUG_PATTERN: &str = "[a-z][a-z0-9-]{0,31}";
const TOOL_NAME_PATTERN: &str = "[A-Za-z][A-Za-z0-9_-]*";
const HALVES: [&str; 2] = ["page", "service"];
const TOOL_RESULTS: [&str; 2] = ["value", "outputs"];
const PLACEMENTS: [&str; 2] = ["local", "target"];
const CONTROL_KINDS: [&str; 3] = ["button", "toggle", "slot"];
const HOST_TABS: [&str; 2] = ["code", "view"];
const HASPOPUP: [&str; 2] = ["menu", "dialog"];
const CLAIMS: [&str; 2] = ["automatic", "explicit"];
const GROUP_MEMBERS: [&str; 3] = ["label", "controls", "when"];
const STYLES: &str = "`styles` is a list of paths of `.css` files inside `page/`";

/// A refused manifest: the message names the plugin folder and the member.
pub(crate) type Refusal = String;

/// The JSON type a manifest entry member must have.
#[derive(Clone, Copy)]
enum Kind {
    Str,
    List,
    Dict,
    Bool,
    /// An int or a float (a JSON `true` also passes here, as it does for Python's `int`; the
    /// member's own check then refuses it by name).
    Number,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Str => "str",
            Self::List => "list",
            Self::Dict => "dict",
            Self::Bool => "bool",
            Self::Number => "number",
        }
    }

    fn fits(self, value: &Value) -> bool {
        match self {
            Self::Str => value.is_string(),
            Self::List => value.is_array(),
            Self::Dict => value.is_object(),
            Self::Bool => value.is_boolean(),
            Self::Number => value.is_number() || value.is_boolean(),
        }
    }
}

use Kind::{Bool, Dict, List, Number, Str};

/// One member of a list entry: its key, its type and whether it is required.
type Member = (&'static str, Kind, bool);

/// The list members of a manifest and the members of each of their entries.
const ENTRIES: [(&str, &[Member]); 11] = [
    (
        "files",
        &[
            ("kind", Str, true),
            ("glob", Str, true),
            ("label", Str, true),
            ("sidecars", List, false),
            ("claim", Str, false),
        ],
    ),
    (
        "views",
        &[
            ("id", Str, true),
            ("label", Str, true),
            ("files", List, true),
            ("embeddable", Dict, false),
            ("home", Bool, false),
        ],
    ),
    (
        "commands",
        &[
            ("id", Str, true),
            ("label", Str, true),
            ("icon", Str, false),
            ("title", Str, false),
            ("haspopup", Str, false),
            ("keys", Str, false),
            ("when", Str, false),
        ],
    ),
    (
        "ribbon",
        &[
            ("tab", Str, false),
            ("into", Str, false),
            ("before", Str, false),
            ("when", Str, false),
            ("groups", List, true),
        ],
    ),
    (
        "panes",
        &[
            ("id", Str, true),
            ("label", Str, true),
            ("when", Str, false),
        ],
    ),
    (
        "tools",
        &[
            ("name", Str, true),
            ("description", Str, true),
            ("inputSchema", Dict, true),
            ("half", Str, true),
            ("timeout", Number, false),
            ("result", Str, false),
        ],
    ),
    ("exports", &[("format", Str, true), ("label", Str, true)]),
    (
        "quickAccess",
        &[
            ("command", Str, false),
            ("slot", Str, false),
            ("when", Str, false),
        ],
    ),
    (
        "panels",
        &[
            ("id", Str, true),
            ("label", Str, true),
            ("icon", Str, false),
            ("default", Bool, false),
        ],
    ),
    (
        "backstage",
        &[
            ("id", Str, true),
            ("label", Str, true),
            ("default", Bool, false),
        ],
    ),
    ("windows", &[("id", Str, true), ("view", Str, true)]),
];

/// The entries of list member `member` (none when it is absent).
fn entries<'a>(manifest: &'a Map<String, Value>, member: &str) -> &'a [Value] {
    manifest
        .get(member)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// A string member of an entry already checked by [`check_entries`] ("" when absent).
fn text<'a>(entry: &'a Value, key: &str) -> &'a str {
    entry[key].as_str().unwrap_or("")
}

fn has_members(entry: &Value, key: &str) -> bool {
    entry.get(key).is_some()
}

/// The ids of the manifest's commands.
fn command_ids(manifest: &Map<String, Value>) -> Vec<&str> {
    entries(manifest, "commands")
        .iter()
        .map(|command| text(command, "id"))
        .collect()
}

/// Check each entry of every list member: required keys present, every key of its type, no
/// other key.
fn check_entries(manifest: &Map<String, Value>, where_: &str) -> Result<(), Refusal> {
    for (member, keys) in ENTRIES {
        match manifest.get(member) {
            None => continue,
            Some(Value::Array(_)) => {}
            Some(_) => return Err(format!("{where_}: `{member}` must be a list")),
        }
        for (number, entry) in entries(manifest, member).iter().enumerate() {
            let here = format!("{where_}: {member}[{number}]");
            let Value::Object(fields) = entry else {
                return Err(format!("{here} must be an object"));
            };
            for (key, kind, required) in keys.iter().copied() {
                match fields.get(key) {
                    None if required => return Err(format!("{here}: `{key}` is required")),
                    Some(value) if !kind.fits(value) => {
                        return Err(format!("{here}: `{key}` must be a {}", kind.name()));
                    }
                    _ => {}
                }
            }
            let mut unknown: Vec<&String> = fields
                .keys()
                .filter(|key| !keys.iter().any(|(known, ..)| known == key))
                .collect();
            unknown.sort();
            if let Some(first) = unknown.first() {
                return Err(format!("{here}: unknown member `{first}`"));
            }
        }
    }
    Ok(())
}

fn is_id(text: &str) -> bool {
    let mut chars = text.chars();
    (2..=16).contains(&text.len())
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

fn is_slug(text: &str) -> bool {
    let mut chars = text.chars();
    (1..=32).contains(&text.len())
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn is_tool_name(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// True when `path` names a `.css` file inside a plugin's `page/` folder, relative to it.
fn is_page_stylesheet(path: &Value) -> bool {
    let Some(path) = path.as_str() else {
        return false;
    };
    // `ends_with` on bytes: the extension is compared exactly, as the contract states
    path.as_bytes().ends_with(b".css")
        && !path.starts_with('/')
        && !path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
}

/// What contract 1.1 added: sidecars, quick access, popups, slugs, windows, styles.
fn check_contract_1_1(manifest: &Map<String, Value>, where_: &str) -> Result<(), Refusal> {
    let commands = command_ids(manifest);
    let styles = manifest.get("styles").unwrap_or(&Value::Null);
    let styles_fit = match styles {
        Value::Null if !manifest.contains_key("styles") => true,
        Value::Array(paths) => paths.iter().all(is_page_stylesheet),
        _ => false,
    };
    if !styles_fit {
        return Err(format!("{where_}: {STYLES}"));
    }
    for (number, command) in entries(manifest, "commands").iter().enumerate() {
        let popup = command["haspopup"].as_str().unwrap_or(HASPOPUP[0]);
        if !HASPOPUP.contains(&popup) {
            return Err(format!(
                "{where_}: commands[{number}]: `haspopup` is one of ('menu', 'dialog')"
            ));
        }
    }
    for (number, entry) in entries(manifest, "files").iter().enumerate() {
        let sidecars = entry["sidecars"].as_array().map_or(&[][..], Vec::as_slice);
        if !sidecars.iter().all(Value::is_string) {
            return Err(format!(
                "{where_}: files[{number}]: `sidecars` must be a list of strings"
            ));
        }
        if !CLAIMS.contains(&entry["claim"].as_str().unwrap_or(CLAIMS[0])) {
            return Err(format!(
                "{where_}: files[{number}]: `claim` is one of ('automatic', 'explicit')"
            ));
        }
    }
    check_quick_access(manifest, where_, &commands)?;
    check_slugs_and_windows(manifest, where_)
}

fn check_quick_access(
    manifest: &Map<String, Value>,
    where_: &str,
    commands: &[&str],
) -> Result<(), Refusal> {
    for (number, entry) in entries(manifest, "quickAccess").iter().enumerate() {
        let here = format!("{where_}: quickAccess[{number}]");
        let has_command = has_members(entry, "command");
        if has_command == has_members(entry, "slot") {
            let both = if has_command { "both" } else { "neither" };
            return Err(format!("{here} names a `command` or a `slot`, not {both}"));
        }
        if has_command && !commands.contains(&text(entry, "command")) {
            return Err(format!(
                "{here} names command {}, which `commands` does not define",
                repr_str(text(entry, "command"))
            ));
        }
    }
    Ok(())
}

fn check_slugs_and_windows(manifest: &Map<String, Value>, where_: &str) -> Result<(), Refusal> {
    for member in ["panels", "backstage", "windows"] {
        for (number, entry) in entries(manifest, member).iter().enumerate() {
            if !is_slug(text(entry, "id")) {
                return Err(format!(
                    "{where_}: {member}[{number}]: id must match {SLUG_PATTERN}, not {}",
                    repr_str(text(entry, "id"))
                ));
            }
        }
    }
    let views = entries(manifest, "views");
    let homes: Vec<usize> = views
        .iter()
        .enumerate()
        .filter(|(_, view)| view["home"] == true)
        .map(|(number, _)| number)
        .collect();
    if let Some(second) = homes.get(1) {
        return Err(format!("{where_}: views[{second}] is a second `home` view"));
    }
    for (number, entry) in entries(manifest, "windows").iter().enumerate() {
        if !views.iter().any(|view| view["id"] == entry["view"]) {
            return Err(format!(
                "{where_}: windows[{number}] names view {}, which `views` does not define",
                repr_str(text(entry, "view"))
            ));
        }
    }
    Ok(())
}

/// Each ribbon tab (its own or a host tab it joins), its groups and their controls.
fn check_ribbon(manifest: &Map<String, Value>, where_: &str) -> Result<(), Refusal> {
    let commands = command_ids(manifest);
    for (number, tab) in entries(manifest, "ribbon").iter().enumerate() {
        let here = format!("{where_}: ribbon[{number}]");
        let (has_tab, has_into) = (has_members(tab, "tab"), has_members(tab, "into"));
        if has_tab == has_into {
            let both = if has_tab { "both" } else { "neither" };
            return Err(format!("{here} names a `tab` or an `into`, not {both}"));
        }
        if has_into && !HOST_TABS.contains(&text(tab, "into")) {
            return Err(format!("{here}: `into` is one of ('code', 'view')"));
        }
        if has_members(tab, "before") && has_into {
            return Err(format!("{here}: `before` places a `tab`, not an `into`"));
        }
        if has_members(tab, "before") && !HOST_TABS.contains(&text(tab, "before")) {
            return Err(format!("{here}: `before` is one of ('code', 'view')"));
        }
        for group in tab["groups"].as_array().map_or(&[][..], Vec::as_slice) {
            check_group(group, where_, &commands)?;
        }
    }
    Ok(())
}

fn check_group(group: &Value, where_: &str, commands: &[&str]) -> Result<(), Refusal> {
    let fits = group.as_object().is_some_and(|fields| {
        fields
            .keys()
            .all(|key| GROUP_MEMBERS.contains(&key.as_str()))
            && fields.get("label").is_some_and(Value::is_string)
            && fields.get("controls").is_some_and(Value::is_array)
            && fields.get("when").is_none_or(Value::is_string)
    });
    if !fits {
        return Err(format!(
            "{where_}: ribbon groups are {{label, controls: [...], when?}}"
        ));
    }
    for control in group["controls"].as_array().map_or(&[][..], Vec::as_slice) {
        let kind = control.get("kind").and_then(Value::as_str);
        if !kind.is_some_and(|kind| CONTROL_KINDS.contains(&kind)) {
            return Err(format!(
                "{where_}: ribbon control kind is one of ('button', 'toggle', 'slot')"
            ));
        }
        if kind == Some("slot") {
            if !control.get("slot").is_some_and(Value::is_string) {
                return Err(format!("{where_}: a `slot` control names its `slot`"));
            }
        } else if !control
            .get("command")
            .and_then(Value::as_str)
            .is_some_and(|command| commands.contains(&command))
        {
            let named = control
                .get("command")
                .map_or_else(|| "None".to_owned(), repr);
            return Err(format!(
                "{where_}: ribbon control names command {named}, which `commands` does not define"
            ));
        }
    }
    Ok(())
}

/// The `service` member: placement, then a process `command` or the name of a half `linked`
/// into the app (which runs in the app, so only `local`), and timeouts.
fn check_service(service: &Value, where_: &str) -> Result<(), Refusal> {
    let placement = service.get("placement").and_then(Value::as_str);
    let command = service.get("command").and_then(Value::as_array);
    let command_fits = service.get("linked").is_none()
        && command.is_some_and(|argv| !argv.is_empty() && argv.iter().all(Value::is_string));
    let linked_fits = service
        .get("linked")
        .and_then(Value::as_str)
        .is_some_and(|name| !name.is_empty())
        && command.is_none()
        && placement == Some("local");
    let fits = service.is_object()
        && placement.is_some_and(|placement| PLACEMENTS.contains(&placement))
        && (command_fits || linked_fits);
    if !fits {
        return Err(format!(
            "{where_}: `service` is {{placement: {}, command: [argv]}} or {{placement: local, linked: name}}",
            PLACEMENTS.join("|")
        ));
    }
    let timeouts_fit = match service.get("timeouts") {
        None => true,
        Some(Value::Object(timeouts)) => timeouts.values().all(positive_number),
        Some(_) => false,
    };
    if !timeouts_fit {
        return Err(format!(
            "{where_}: `service.timeouts` is {{method: seconds}} with positive seconds"
        ));
    }
    Ok(())
}

fn positive_number(value: &Value) -> bool {
    value.as_f64().is_some_and(|seconds| seconds > 0.0)
}

/// Each tool: name, half, result kind, wait and input schema.
fn check_tools(
    manifest: &Map<String, Value>,
    where_: &str,
    has_service: bool,
) -> Result<(), Refusal> {
    for tool in entries(manifest, "tools") {
        let name = text(tool, "name");
        if !is_tool_name(name) {
            return Err(format!(
                "{where_}: tool name {} must match {TOOL_NAME_PATTERN}",
                repr_str(name)
            ));
        }
        let half = text(tool, "half");
        if !HALVES.contains(&half) {
            return Err(format!(
                "{where_}: tool {name} `half` must be one of ('page', 'service')"
            ));
        }
        if !TOOL_RESULTS.contains(&tool["result"].as_str().unwrap_or(TOOL_RESULTS[0])) {
            return Err(format!(
                "{where_}: tool {name} `result` must be one of ('value', 'outputs')"
            ));
        }
        if tool
            .get("timeout")
            .is_some_and(|wait| !positive_number(wait))
        {
            return Err(format!(
                "{where_}: tool {name} `timeout` is positive seconds"
            ));
        }
        if half == "service" && !has_service {
            return Err(format!(
                "{where_}: tool {name} is a service tool but there is no `service`"
            ));
        }
        if tool["inputSchema"]["type"] != "object" {
            return Err(format!(
                "{where_}: tool {name} `inputSchema` must be an object schema"
            ));
        }
    }
    Ok(())
}

/// Check that `manifest` fits contract 1; `folder` is the plugin's folder name.
///
/// # Errors
/// The first thing that does not fit, worded for the plugin's author.
pub(crate) fn check_manifest(manifest: &Value, folder: &str) -> Result<(), Refusal> {
    let where_ = format!("plugin {folder}");
    let Value::Object(fields) = manifest else {
        return Err(format!("{where_}: the manifest must be a JSON object"));
    };
    let id = fields.get("id").unwrap_or(&Value::Null);
    let Some(id) = id.as_str().filter(|id| is_id(id)) else {
        return Err(format!(
            "{where_}: `id` must match {ID_PATTERN}, not {}",
            repr(id)
        ));
    };
    if id != folder {
        return Err(format!(
            "{where_}: `id` {} must equal the folder name",
            repr_str(id)
        ));
    }
    let contract = fields.get("contract").unwrap_or(&Value::Null);
    if !contract.is_number() || contract.as_f64() != Some(CONTRACT) {
        return Err(format!(
            "{where_}: `contract` must be 1, not {}",
            repr(contract)
        ));
    }
    for key in ["version", "name"] {
        if fields
            .get(key)
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        {
            return Err(format!("{where_}: `{key}` must be a non-empty string"));
        }
    }
    check_entries(fields, &where_)?;
    for command in command_ids(fields) {
        if command
            .strip_prefix(id)
            .and_then(|rest| rest.strip_prefix('.'))
            .is_none_or(str::is_empty)
        {
            return Err(format!(
                "{where_}: command id {} must be {id}.<name>",
                repr_str(command)
            ));
        }
    }
    check_ribbon(fields, &where_)?;
    check_contract_1_1(fields, &where_)?;
    let service = fields.get("service").filter(|service| !service.is_null());
    if let Some(service) = service {
        check_service(service, &where_)?;
    }
    check_tools(fields, &where_, service.is_some())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn sample() -> Value {
        json!({"id": "sample", "contract": 1, "version": "1", "name": "Echo",
               "commands": [{"id": "sample.say", "label": "Say"}],
               "service": {"placement": "local", "command": ["python", "s.py"]},
               "tools": [{"name": "ping", "description": "d", "half": "service",
                          "inputSchema": {"type": "object"}}]})
    }

    fn refusal(edit: impl FnOnce(&mut Value)) -> String {
        let mut manifest = sample();
        edit(&mut manifest);
        check_manifest(&manifest, "sample").expect_err("the edit makes it invalid")
    }

    #[test]
    fn a_manifest_that_fits_contract_one_passes() {
        assert_eq!(check_manifest(&sample(), "sample"), Ok(()));
    }

    #[test]
    fn a_bad_id_is_refused_with_the_value_quoted_as_python_does() {
        for bad in [json!("Echo"), json!("e"), json!("has_underscore"), json!(7)] {
            let error = refusal(|m| m["id"] = bad.clone());
            assert!(
                error.starts_with("plugin sample: `id` must match"),
                "{error}"
            );
        }
        assert!(refusal(|m| m["id"] = json!(7)).ends_with(", not 7"));
        assert!(refusal(|m| m["id"] = json!("other")).contains("must equal the folder name"));
    }

    #[test]
    fn only_the_integer_one_is_contract_one() {
        for bad in [json!(2), json!("1"), json!(true), json!(null)] {
            assert!(refusal(|m| m["contract"] = bad.clone()).contains("`contract` must be 1"));
        }
    }

    #[test]
    fn an_entry_without_a_required_member_or_with_an_unknown_one_is_refused() {
        assert!(refusal(|m| m["commands"] = json!([{"label": "x"}])).contains("`id` is required"));
        let unknown = refusal(|m| m["commands"][0]["zzz"] = json!(1));
        assert!(
            unknown.contains("commands[0]: unknown member `zzz`"),
            "{unknown}"
        );
    }

    #[test]
    fn a_command_id_must_start_with_the_plugin_id() {
        let error = refusal(|m| m["commands"][0]["id"] = json!("other.say"));
        assert!(error.contains("must be sample.<name>"), "{error}");
    }

    #[test]
    fn a_service_tool_needs_a_service_and_a_wait_must_be_positive() {
        assert!(
            refusal(|m| drop(m.as_object_mut().map(|o| o.remove("service"))))
                .contains("is a service tool but there is no `service`")
        );
        for wait in [json!(0), json!(-1), json!(true)] {
            let error = refusal(|m| m["tools"][0]["timeout"] = wait.clone());
            assert!(error.contains("`timeout` is positive seconds"), "{error}");
        }
    }

    #[test]
    fn a_linked_half_runs_in_the_app_so_it_is_local_and_names_no_command() {
        let linked = json!({"placement": "local", "linked": "sample"});
        let mut manifest = sample();
        manifest["service"] = linked.clone();
        assert_eq!(check_manifest(&manifest, "sample"), Ok(()));
        for service in [
            json!({"placement": "target", "linked": "sample"}),
            json!({"placement": "local", "linked": "sample", "command": ["s"]}),
            json!({"placement": "local", "linked": ""}),
        ] {
            let error = refusal(|m| m["service"] = service.clone());
            assert!(
                error.contains("{placement: local, linked: name}"),
                "{error}"
            );
        }
    }

    #[test]
    fn a_ribbon_control_must_name_a_defined_command() {
        let error = refusal(|m| {
            m["ribbon"] = json!([{"tab": "T", "groups": [
                {"label": "g", "controls": [{"kind": "button", "command": "sample.nope"}]}]}]);
        });
        assert!(error.contains("names command 'sample.nope'"), "{error}");
    }

    #[test]
    fn contract_1_1_members_that_do_not_fit_are_refused_by_name() {
        assert!(refusal(|m| m["styles"] = json!(["../x.css"])).contains("`styles` is a list"));
        assert!(
            refusal(|m| m["panels"] = json!([{"id": "Bad", "label": "p"}]))
                .contains("id must match [a-z][a-z0-9-]{0,31}, not 'Bad'")
        );
        assert!(
            refusal(|m| m["windows"] = json!([{"id": "w", "view": "v"}]))
                .contains("names view 'v', which `views` does not define")
        );
    }
}
