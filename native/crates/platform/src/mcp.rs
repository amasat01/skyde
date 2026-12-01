//! The agent endpoint: MCP over HTTP (JSON-RPC 2.0), and the tools an agent can call.
//!
//! MCP "Streamable HTTP" in its smallest form: every POST gets one plain JSON reply (no event
//! stream, no sessions). The subset served is `initialize`, `notifications/initialized`, `ping`,
//! `tools/list` and `tools/call`. The token and Origin rules are the server guard's. A plugin's
//! tools are listed as `<plugin id>_<tool name>`: a `service` tool goes to the plugin's service
//! half, a `page` tool to the editor page; the bus tools act on the bus; any other host tool
//! goes to the page.

use std::sync::Arc;
use std::time::Duration;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use serde_json::{Map, Value, json};
use skyde_core::Host;

use crate::Platform;
use crate::page_requests::PageRequests;
use crate::plugins::Plugin;
use crate::pyrepr::dumps;
use crate::service::Context;

/// The protocol versions served, newest first.
const PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const PARSE_ERROR: i64 = -32700;
/// Seconds the page gets to answer a tool whose manifest names no wait.
const PAGE_TIMEOUT: f64 = 30.0;

/// A JSON-RPC error reply.
fn failure(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// A text content block.
fn text(value: &str) -> Value {
    json!({"type": "text", "text": value})
}

/// The tools the host itself offers.
fn host_tools() -> Vec<Value> {
    vec![
        json!({"name": "open_view",
               "description": "Open a workspace file in the app: in the view of the plugin that claims its file kind, else as a code file tab.",
               "inputSchema": {"type": "object",
                   "properties": {"path": {"type": "string", "description": "path in the workspace"}},
                   "required": ["path"]}}),
        json!({"name": "bus_list",
               "description": "List the bus topics: name, type and last sequence number.",
               "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "bus_read",
               "description": "Read the newest message of a bus topic: topic, seq, t (ms) and value; an array value is {dtype, shape, data: base64}.",
               "inputSchema": {"type": "object", "properties": {"topic": {"type": "string"}},
                               "required": ["topic"]}}),
        json!({"name": "bus_write",
               "description": "Publish a value on a bus topic under agent/ (declaring its type first if needed). Types: scalar (number, string, boolean), table ({columns, rows}), array ({dtype, shape, data: base64}).",
               "inputSchema": {"type": "object",
                   "properties": {"topic": {"type": "string"}, "type": {"type": "string"}, "value": {}},
                   "required": ["topic", "type", "value"]}}),
    ]
}

fn host_tool(name: &str) -> Option<Value> {
    host_tools().into_iter().find(|tool| tool["name"] == name)
}

/// The plugin and tool entry when `name` is `<plugin id>_<tool name>` of a loaded plugin; a host
/// tool name is never read as a plugin's.
fn split_plugin_tool<'a>(platform: &'a Platform, name: &str) -> Option<(&'a Plugin, &'a Value)> {
    if host_tool(name).is_some() {
        return None;
    }
    let (plugin_id, tool_name) = name.split_once('_')?;
    let plugin = platform.plugins.get(plugin_id)?;
    Some((plugin, plugin.tool(tool_name)?))
}

/// The host tools, then each plugin's tools under their `<plugin id>_<name>`.
fn tool_list(platform: &Platform) -> Vec<Value> {
    let mut tools = host_tools();
    for (plugin, tool) in platform.plugins.tools() {
        tools.push(json!({
            "name": format!("{}_{}", plugin.id, tool["name"].as_str().unwrap_or_default()),
            "description": tool["description"],
            "inputSchema": tool["inputSchema"],
        }));
    }
    tools
}

fn type_fits(kind: &str, value: &Value) -> Option<bool> {
    Some(match kind {
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        _ => return None,
    })
}

/// Refuse unless `name` is a tool and `args` fit its input schema. The subset checked is
/// `required`, `type` and `minimum`; a property without a `type` accepts any value.
fn check_arguments(platform: &Platform, name: &Value, args: &Value) -> Result<(), String> {
    let known = name.as_str().and_then(|name| {
        split_plugin_tool(platform, name)
            .map(|(_, tool)| tool["inputSchema"].clone())
            .or_else(|| host_tool(name).map(|tool| tool["inputSchema"].clone()))
    });
    let Some(schema) = known else {
        return Err(format!(
            "unknown tool {}",
            name.as_str().map_or_else(|| dumps(name), str::to_owned)
        ));
    };
    let name = name.as_str().unwrap_or_default();
    let Some(args) = args.as_object() else {
        return Err(format!("{name}: arguments are an object"));
    };
    for key in schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if !args.contains_key(key) {
            return Err(format!("{name}: argument {key} is required"));
        }
    }
    for (key, value) in args {
        let Some(spec) = schema["properties"].get(key) else {
            return Err(format!("{name}: unknown argument {key}"));
        };
        let Some(kind) = spec.get("type").and_then(Value::as_str) else {
            continue;
        };
        match type_fits(kind, value) {
            None => {
                return Err(format!(
                    "{name}: argument {key} has the unsupported type {kind}"
                ));
            }
            Some(false) => return Err(format!("{name}: argument {key} must be of type {kind}")),
            Some(true) => {}
        }
        let minimum = spec.get("minimum").and_then(Value::as_f64);
        let below = minimum
            .zip(value.as_f64())
            .is_some_and(|(minimum, number)| number < minimum);
        if below {
            return Err(format!(
                "{name}: argument {key} is at least {}",
                spec["minimum"]
            ));
        }
    }
    Ok(())
}

/// The content blocks of one stored cell output event (stream, error, display, result).
fn output_blocks(event: &Value) -> Vec<Value> {
    let content = &event["content"];
    match event["type"].as_str() {
        Some("stream") => vec![text(content["text"].as_str().unwrap_or_default())],
        Some("error") => {
            let summary = format!(
                "{}: {}",
                content["ename"].as_str().unwrap_or("None"),
                content["evalue"].as_str().unwrap_or("None")
            );
            let lines: Vec<&str> = content["traceback"].as_array().map_or(vec![], |lines| {
                lines.iter().filter_map(Value::as_str).collect()
            });
            vec![text(&if lines.is_empty() {
                summary
            } else {
                lines.join("\n")
            })]
        }
        _ => {
            let data = &content["data"];
            let mut blocks: Vec<Value> =
                data["text/plain"].as_str().map(text).into_iter().collect();
            if let Some(png) = data["image/png"].as_str() {
                blocks.push(json!({"type": "image", "mimeType": "image/png", "data": png}));
            }
            blocks
        }
    }
}

/// Content blocks for a cell answer `{status?, outputs}`: the status line, then each output.
fn cell_blocks(result: &Value) -> Result<Vec<Value>, String> {
    let outputs = result["outputs"]
        .as_array()
        .filter(|outputs| outputs.iter().all(Value::is_object));
    let Some(outputs) = outputs else {
        return Err("the page answered without outputs: expected a list of output events".into());
    };
    let mut blocks = Vec::new();
    if let Some(status) = result.get("status") {
        let shown = status.as_str().map_or_else(|| dumps(status), str::to_owned);
        blocks.push(text(&format!("status: {shown}")));
    }
    for event in outputs {
        blocks.extend(output_blocks(event));
    }
    Ok(blocks)
}

/// The image content block of a tool value `{image: <base64 png>}`, if it is one.
fn image_block(value: &Value) -> Option<Value> {
    let members = value.as_object().filter(|members| members.len() == 1)?;
    let png = members.get("image")?.as_str()?;
    Some(json!({"type": "image", "mimeType": "image/png", "data": png}))
}

/// `bus_list`, `bus_read` and `bus_write` (writer `agent`).
fn call_bus_tool(platform: &Platform, name: &str, args: &Value) -> Result<Value, String> {
    let topic = args["topic"].as_str().unwrap_or_default();
    let content = match name {
        "bus_list" => dumps(&platform.bus.listing()),
        "bus_read" => match platform.bus.latest(topic) {
            Some(message) => dumps(&message.to_json()),
            None => return Err(format!("topic {topic} has no message")),
        },
        _ => {
            let kind = args["type"].as_str().unwrap_or_default();
            platform
                .bus
                .declare("agent", topic, kind)
                .map_err(|error| error.to_string())?;
            let message = platform
                .bus
                .publish("agent", topic, &args["value"])
                .map_err(|error| error.to_string())?;
            dumps(&json!({"topic": message.topic, "seq": message.seq}))
        }
    };
    Ok(json!({"content": [text(&content)]}))
}

/// A tool of a plugin, in its half. A value `{image}` of either half is answered as image content.
async fn call_plugin_tool(
    ctx: &Context,
    plugin: &Plugin,
    tool: &Value,
    args: &Value,
) -> Result<Value, String> {
    let tool_name = tool["name"].as_str().unwrap_or_default();
    if tool["half"] == "service" {
        let params = json!({"name": tool_name, "arguments": args});
        let result = ctx
            .platform
            .services
            .call(ctx, &plugin.id, "tools/call", params)
            .await
            .map_err(|error| error.message)?;
        return Ok(image_block(&result).map_or(result, |block| json!({"content": [block]})));
    }
    if !PageRequests::editor_connected(&ctx.host) {
        return Err(format!(
            "no editor page is connected: open the app to use plugin {}",
            plugin.id
        ));
    }
    let payload = json!({"plugin": plugin.id, "tool": tool_name, "args": args});
    // a call's own `timeout` (the tool's schema declares it) outlasts the manifest's wait
    let wait = args["timeout"]
        .as_f64()
        .or(tool["timeout"].as_f64())
        .unwrap_or(PAGE_TIMEOUT);
    let what = format!("answer {}_{tool_name}", plugin.id);
    let result = ask_page(ctx, "agent_request", payload, wait, &what).await?;
    if tool["result"] == "outputs" {
        return Ok(json!({"content": cell_blocks(&result)?}));
    }
    let block = image_block(&result).unwrap_or_else(|| text(&dumps(&result)));
    Ok(json!({"content": [block]}))
}

async fn ask_page(
    ctx: &Context,
    kind: &str,
    payload: Value,
    wait: f64,
    what: &str,
) -> Result<Value, String> {
    let members: Map<String, Value> = payload.as_object().cloned().unwrap_or_default();
    ctx.platform
        .requests
        .ask(
            &ctx.host,
            kind,
            members,
            Duration::from_secs_f64(wait),
            what,
        )
        .await
        .map_err(|error| error.to_string())
}

/// Carry out tool `name`; its MCP result `{content, isError?}`. A failure of the tool itself is
/// a result with `isError`; arguments that do not fit are the caller's protocol error.
async fn call_tool(ctx: &Context, name: &Value, args: &Value) -> Result<Value, String> {
    check_arguments(&ctx.platform, name, args)?;
    let name = name.as_str().unwrap_or_default();
    let done = if let Some((plugin, tool)) = split_plugin_tool(&ctx.platform, name) {
        call_plugin_tool(ctx, plugin, tool, args).await
    } else if name.starts_with("bus_") {
        call_bus_tool(&ctx.platform, name, args)
    } else {
        let payload = json!({"tool": name, "args": args});
        ask_page(
            ctx,
            "agent_request",
            payload,
            PAGE_TIMEOUT,
            &format!("answer {name}"),
        )
        .await
        .map(|result| json!({"content": [text(&dumps(&result))]}))
    };
    Ok(done.unwrap_or_else(|message| json!({"content": [text(&message)], "isError": true})))
}

/// The JSON-RPC reply to one request with an id.
async fn respond(ctx: &Context, method: &str, params: &Value, id: &Value) -> Value {
    let result = match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or_default();
            let version = PROTOCOLS
                .iter()
                .find(|known| **known == asked)
                .unwrap_or(&PROTOCOLS[0]);
            json!({"protocolVersion": version, "capabilities": {"tools": {}},
                   "serverInfo": {"name": "SkyDE", "version": "1"}})
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tool_list(&ctx.platform)}),
        "tools/call" => {
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match call_tool(ctx, &params["name"], &args).await {
                Ok(result) => result,
                Err(message) => return failure(id, INVALID_PARAMS, &message),
            }
        }
        _ => return failure(id, METHOD_NOT_FOUND, &format!("unknown method {method}")),
    };
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// `POST /mcp`: one JSON-RPC message; a notification is acknowledged with 202 and no body.
pub(crate) async fn endpoint(
    State(host): State<Arc<Host>>,
    Extension(platform): Extension<Arc<Platform>>,
    body: Bytes,
) -> Response {
    let Ok(message) = serde_json::from_slice::<Value>(&body) else {
        return Json(failure(&Value::Null, PARSE_ERROR, "the body is not JSON")).into_response();
    };
    let Some(method) = message["method"].as_str().filter(|_| message.is_object()) else {
        let reason = "one JSON-RPC request object with a method";
        return Json(failure(&Value::Null, INVALID_REQUEST, reason)).into_response();
    };
    let Some(id) = message.get("id") else {
        return StatusCode::ACCEPTED.into_response();
    };
    let params = message
        .get("params")
        .filter(|params| params.is_object())
        .cloned();
    let params = params.unwrap_or_else(|| json!({}));
    let ctx = Context { host, platform };
    Json(respond(&ctx, method, &params, id).await).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_answer_becomes_a_status_line_and_one_block_per_output() {
        let answer = json!({"status": "ok", "outputs": [
            {"type": "stream", "content": {"text": "hi\n"}},
            {"type": "error", "content": {"ename": "E", "evalue": "v", "traceback": []}},
            {"type": "result", "content": {"data": {"text/plain": "3", "image/png": "AAAA"}}}]});
        let blocks = cell_blocks(&answer).unwrap_or_default();
        let texts: Vec<&str> = blocks.iter().filter_map(|b| b["text"].as_str()).collect();
        assert_eq!(texts, ["status: ok", "hi\n", "E: v", "3"]);
        assert_eq!(blocks[4]["mimeType"], "image/png");
        assert!(cell_blocks(&json!({"outputs": 3})).is_err());
    }

    #[test]
    fn an_image_value_is_exactly_one_member_named_image() {
        assert!(image_block(&json!({"image": "AAAA"})).is_some());
        assert!(image_block(&json!({"image": "AAAA", "x": 1})).is_none());
        assert!(image_block(&json!({"image": 1})).is_none());
    }

    #[test]
    fn a_schema_type_is_checked_with_json_numbers_never_booleans() {
        assert_eq!(type_fits("integer", &json!(1)), Some(true));
        assert_eq!(type_fits("integer", &json!(1.5)), Some(false));
        assert_eq!(type_fits("number", &json!(true)), Some(false));
        assert_eq!(type_fits("blob", &json!(1)), None);
    }
}
