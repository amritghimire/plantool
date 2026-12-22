use super::{
    emit, shorten, EventSink, ModelOption, PermissionOption, ProviderEvent, RunInput, RunOptions,
};
use anyhow::Context;
use plantool_core::PermissionMode;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::sync::mpsc;

static LAST_MODELS: Mutex<Vec<ModelOption>> = Mutex::new(Vec::new());

// `agy models` asks the network and takes seconds, so answer from the last good list and refresh it
// behind the caller. Failures are never remembered: Re-check after signing in must ask again.
pub fn models(exe: &Path) -> Result<Vec<ModelOption>, String> {
    let known = LAST_MODELS.lock().map(|m| m.clone()).unwrap_or_default();
    if known.is_empty() {
        return fetch_models(exe);
    }
    let exe = exe.to_path_buf();
    std::thread::spawn(move || {
        if fetch_models(&exe).is_err() {
            if let Ok(mut last) = LAST_MODELS.lock() {
                last.clear();
            }
        }
    });
    Ok(known)
}

fn fetch_models(exe: &Path) -> Result<Vec<ModelOption>, String> {
    let out = super::cli_output(exe, &["models"], Duration::from_secs(15)).map_err(|e| {
        if e.contains("sign in") {
            "Not signed in. Run `agy login` and Re-check.".to_string()
        } else {
            e
        }
    })?;
    let models: Vec<_> = out
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(id, label)| ModelOption {
            id: id.trim().into(),
            label: label.trim().into(),
        })
        .collect();
    if let Ok(mut last) = LAST_MODELS.lock() {
        *last = models.clone();
    }
    Ok(models)
}

struct Rpc {
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    next_id: u64,
}

impl Rpc {
    async fn write(&mut self, mut v: Value) -> anyhow::Result<()> {
        v["jsonrpc"] = json!("2.0");
        self.stdin.write_all(format!("{v}\n").as_bytes()).await?;
        self.stdin.flush().await?;
        Ok(())
    }

    async fn send(&mut self, method: &str, params: Value) -> anyhow::Result<u64> {
        self.next_id += 1;
        let id = self.next_id;
        self.write(json!({ "id": id, "method": method, "params": params }))
            .await?;
        Ok(id)
    }

    // Only for setup, before a prompt is running: anything else that arrives meanwhile is dropped.
    async fn call(&mut self, method: &str, params: Value) -> anyhow::Result<Value> {
        let id = self.send(method, params).await?;
        while let Some(line) = self.lines.next_line().await? {
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if v.get("method").is_none() && v["id"] == id {
                if let Some(error) = v.get("error") {
                    anyhow::bail!("agy {method} failed: {}", rpc_error(error));
                }
                return Ok(v["result"].clone());
            }
        }
        anyhow::bail!("agy closed during {method}")
    }

    async fn open(&mut self, opts: &RunOptions) -> anyhow::Result<String> {
        self.call(
            "initialize",
            json!({ "protocolVersion": 1, "clientCapabilities": {}, "clientInfo": { "name": "plantool", "version": env!("CARGO_PKG_VERSION") } }),
        )
        .await?;
        let mut params = json!({ "cwd": opts.cwd, "mcpServers": [], "additionalDirectories": opts.writable_roots });
        let session = if let Some(id) = &opts.resume {
            params["sessionId"] = json!(id);
            self.call("session/resume", params).await?;
            id.clone()
        } else {
            self.call("session/new", params).await?["sessionId"]
                .as_str()
                .context("agy returned no session id")?
                .to_string()
        };
        if let Some(model) = &opts.model {
            self.call(
                "session/set_model",
                json!({ "sessionId": session, "modelId": model }),
            )
            .await?;
        }
        // Set even for Ask: agy may start in another mode, and a refusal must stop the run.
        self.call(
            "session/set_mode",
            json!({ "sessionId": session, "modeId": mode_id(opts.permission_mode) }),
        )
        .await?;
        Ok(session)
    }
}

fn rpc_error(error: &Value) -> String {
    error["message"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| error.to_string())
}

fn mode_id(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Ask => "default",
        PermissionMode::AcceptEdits => "accept-edits",
        PermissionMode::Auto | PermissionMode::AllowAll => "auto",
    }
}

struct Pending {
    rpc_id: Value,
    options: Vec<Value>,
}

impl Pending {
    fn option(&self, kind: &str) -> Option<String> {
        self.options
            .iter()
            .find(|o| o["kind"].as_str().is_some_and(|k| k.starts_with(kind)))
            .and_then(|o| o["optionId"].as_str())
            .map(str::to_string)
    }

    fn answer(self, option: Option<String>) -> Value {
        let outcome = match option {
            Some(id) => json!({ "outcome": "selected", "optionId": id }),
            None => json!({ "outcome": "cancelled" }),
        };
        json!({ "id": self.rpc_id, "result": { "outcome": outcome } })
    }
}

fn activity_kind(tool: &Value) -> &'static str {
    match tool["kind"].as_str() {
        Some("execute") => "command",
        Some("edit" | "delete" | "move") => "edit",
        _ => "tool",
    }
}

fn tool_title(tool: &Value) -> String {
    let title = tool["title"].as_str().or_else(|| tool["name"].as_str());
    shorten(title.unwrap_or("tool"), 120)
}

fn tool_detail(tool: &Value) -> Option<String> {
    let input = tool.get("rawInput")?;
    let detail = input["CommandLine"]
        .as_str()
        .or_else(|| input["Path"].as_str());
    Some(shorten(
        &detail
            .map(str::to_string)
            .unwrap_or_else(|| input.to_string()),
        3000,
    ))
}

fn tool_output(tool: &Value) -> Option<String> {
    let text: Vec<_> = tool["content"]
        .as_array()?
        .iter()
        .filter_map(|c| c.pointer("/content/text")?.as_str())
        .collect();
    (!text.is_empty()).then(|| shorten(&text.join("\n"), 6000))
}

// The answer arrives in chunks; the transcript also wants each finished message whole.
#[derive(Default)]
struct Reply {
    id: String,
    text: String,
}

impl Reply {
    async fn push(&mut self, sink: &EventSink, id: String, delta: &str) {
        if self.id != id {
            self.finish(sink).await;
            self.id = id;
        }
        self.text.push_str(delta);
        emit(
            sink,
            ProviderEvent::TextDelta {
                delta: delta.into(),
                segment: Some(self.id.clone()),
            },
        )
        .await;
    }

    async fn finish(&mut self, sink: &EventSink) {
        let Reply { id, text } = std::mem::take(self);
        if !text.is_empty() {
            emit(
                sink,
                ProviderEvent::Message {
                    id,
                    role: "assistant".into(),
                    content: text,
                },
            )
            .await;
        }
    }
}

async fn status(sink: &EventSink, label: String, detail: Option<String>) {
    emit(sink, ProviderEvent::Status { label, detail }).await;
}

async fn user_message(sink: &EventSink, id: String, content: String) {
    emit(
        sink,
        ProviderEvent::Message {
            id,
            role: "user".into(),
            content,
        },
    )
    .await;
}

pub async fn run(
    opts: RunOptions,
    mut input: mpsc::Receiver<RunInput>,
    sink: EventSink,
) -> anyhow::Result<()> {
    let exe = opts.executable.clone().unwrap_or_else(|| "agy".into());
    let mut child = Command::new(&exe)
        .arg("acp")
        .current_dir(&opts.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("failed to start {}", exe.display()))?;
    let mut rpc = Rpc {
        stdin: child.stdin.take().context("agy has no stdin")?,
        lines: BufReader::new(child.stdout.take().context("agy has no stdout")?).lines(),
        next_id: 0,
    };
    let mut stderr = child.stderr.take().context("agy has no stderr")?;
    let errors = tokio::spawn(async move {
        let mut kept = Vec::new();
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = stderr.read(&mut buf).await {
            kept.extend_from_slice(&buf[..n]);
            let extra = kept.len().saturating_sub(4096);
            kept.drain(..extra);
        }
        String::from_utf8_lossy(&kept).trim().to_string()
    });

    user_message(&sink, "prompt".into(), opts.prompt.clone()).await;
    let mut queued = vec![opts.prompt.clone()];
    let mut mode = opts.permission_mode;
    let mut sent_mode = opts.permission_mode;
    let mut turn = 0usize;
    let mut active: Option<u64> = None;
    let mut pending: HashMap<String, Pending> = HashMap::new();
    let mut reply = Reply::default();

    let session = {
        let open = rpc.open(&opts);
        tokio::pin!(open);
        loop {
            tokio::select! {
                opened = &mut open => break opened?,
                msg = input.recv() => match msg {
                    Some(RunInput::Text(text)) => {
                        user_message(&sink, format!("u-{}", plantool_core::now()), text.clone()).await;
                        queued.push(text);
                    }
                    Some(RunInput::PermissionMode(next)) => mode = next,
                    Some(RunInput::Stop) | None => return Ok(()),
                    _ => {}
                }
            }
        }
    };
    emit(
        &sink,
        ProviderEvent::ProviderSession {
            session_id: session.clone(),
        },
    )
    .await;
    status(&sink, "antigravity session ready".into(), None).await;

    loop {
        if mode_id(mode) != mode_id(sent_mode) {
            rpc.send(
                "session/set_mode",
                json!({ "sessionId": session, "modeId": mode_id(mode) }),
            )
            .await?;
        }
        sent_mode = mode;
        if active.is_none() && !queued.is_empty() {
            let text = queued.remove(0);
            turn += 1;
            let prompt = super::attachments::acp_prompt(&text, &opts.writable_roots)?;
            active = Some(
                rpc.send(
                    "session/prompt",
                    json!({ "sessionId": session, "prompt": prompt }),
                )
                .await?,
            );
            emit(
                &sink,
                ProviderEvent::TurnStarted {
                    turn_id: format!("t{turn}"),
                },
            )
            .await;
        }
        tokio::select! {
            line = rpc.lines.next_line() => {
                let Some(line) = line? else { break };
                let Ok(v) = serde_json::from_str::<Value>(&line) else {
                    emit(&sink, ProviderEvent::Raw { line: shorten(&line, 500) }).await;
                    continue;
                };
                let params = &v["params"];
                match v["method"].as_str() {
                    Some("session/update") => {
                        let update = &params["update"];
                        let tool_id = update["toolCallId"].as_str().unwrap_or("tool").to_string();
                        match update["sessionUpdate"].as_str() {
                            Some("agent_message_chunk") => {
                                if let Some(text) = update.pointer("/content/text").and_then(Value::as_str) {
                                    let id = format!("t{turn}-{}", update["messageId"].as_str().unwrap_or("reply"));
                                    reply.push(&sink, id, text).await;
                                }
                            }
                            Some("tool_call") => {
                                reply.finish(&sink).await;
                                emit(&sink, ProviderEvent::ActivityStart { id: tool_id, kind: activity_kind(update).into(), title: tool_title(update), detail: tool_detail(update) }).await;
                            }
                            Some("tool_call_update") => {
                                if let Some(done @ ("completed" | "failed")) = update["status"].as_str() {
                                    emit(&sink, ProviderEvent::ActivityComplete { id: tool_id, status: done.into(), output: tool_output(update) }).await;
                                }
                            }
                            _ => {}
                        }
                    }
                    Some("session/request_permission") => {
                        let tool = &params["toolCall"];
                        let request = Pending { rpc_id: v["id"].clone(), options: params["options"].as_array().cloned().unwrap_or_default() };
                        let allow = request.option("allow");
                        if mode == PermissionMode::AllowAll && allow.is_some() {
                            rpc.write(request.answer(allow)).await?;
                            continue;
                        }
                        let (kind, title) = match activity_kind(tool) {
                            "command" => ("command", "Antigravity wants to run a command".to_string()),
                            "edit" => ("file-change", "Antigravity wants to edit files".to_string()),
                            _ => ("tool", format!("Antigravity asks: {}", tool_title(tool))),
                        };
                        let options = request.options.iter().filter_map(|o| Some(PermissionOption { id: o["optionId"].as_str()?.into(), label: o["name"].as_str()?.into() })).collect();
                        let request_id = format!("agy-{}", v["id"]);
                        pending.insert(request_id.clone(), request);
                        emit(&sink, ProviderEvent::Permission { request_id, kind: kind.into(), title, detail: tool_detail(tool), options }).await;
                    }
                    Some(other) => if let Some(id) = v.get("id") {
                        rpc.write(json!({ "id": id, "error": { "code": -32601, "message": format!("unsupported request {other}") } })).await?;
                    },
                    None if active.is_some_and(|id| v["id"] == id) => {
                        active = None;
                        for (request_id, _) in pending.drain() {
                            emit(&sink, ProviderEvent::RequestResolved { request_id }).await;
                        }
                        reply.finish(&sink).await;
                        let (status, error) = match (v.get("error"), v.pointer("/result/stopReason").and_then(Value::as_str)) {
                            (Some(error), _) => ("failed", Some(rpc_error(error))),
                            (None, Some("end_turn")) => ("completed", None),
                            (None, Some("cancelled")) => ("interrupted", None),
                            (None, reason) => ("failed", Some(format!("Antigravity stopped: {}", reason.unwrap_or("no reason given")))),
                        };
                        emit(&sink, ProviderEvent::TurnCompleted { turn_id: format!("t{turn}"), status: status.into(), error }).await;
                    }
                    None => if let Some(error) = v.get("error") {
                        status(&sink, "Antigravity rejected a setting".into(), Some(rpc_error(error))).await;
                    },
                }
            }
            msg = input.recv() => match msg {
                Some(RunInput::Text(text)) => {
                    user_message(&sink, format!("u-{}", plantool_core::now()), text.clone()).await;
                    queued.push(text);
                }
                Some(RunInput::Permission { request_id, decision }) => {
                    if let Some(request) = pending.remove(&request_id) {
                        let known = request.options.iter().any(|o| o["optionId"] == decision.as_str());
                        let option = if known {
                            Some(decision)
                        } else {
                            request.option(if decision.starts_with("allow") { "allow" } else { "reject" })
                        };
                        rpc.write(request.answer(option)).await?;
                        emit(&sink, ProviderEvent::RequestResolved { request_id }).await;
                    }
                }
                Some(RunInput::PermissionMode(next)) => {
                    mode = next;
                    status(&sink, format!("permissions: {mode}"), None).await;
                    if mode == PermissionMode::AllowAll {
                        let ids: Vec<_> = pending.iter().filter(|(_, p)| p.option("allow").is_some()).map(|(id, _)| id.clone()).collect();
                        for request_id in ids {
                            if let Some(request) = pending.remove(&request_id) {
                                let allow = request.option("allow");
                                rpc.write(request.answer(allow)).await?;
                                emit(&sink, ProviderEvent::RequestResolved { request_id }).await;
                            }
                        }
                    }
                }
                Some(RunInput::Stop) | None => {
                    // The agent may live in agy's shared server, so killing our child is not enough.
                    if let Some(id) = active {
                        rpc.write(json!({ "method": "session/cancel", "params": { "sessionId": session } })).await.ok();
                        let _ = tokio::time::timeout(Duration::from_secs(3), async {
                            while let Ok(Some(line)) = rpc.lines.next_line().await {
                                if serde_json::from_str::<Value>(&line).is_ok_and(|v| v.get("method").is_none() && v["id"] == id) {
                                    break;
                                }
                            }
                        }).await;
                    }
                    reply.finish(&sink).await;
                    child.kill().await.ok();
                    status(&sink, "stopped".into(), None).await;
                    return Ok(());
                }
                _ => {}
            }
        }
    }
    reply.finish(&sink).await;
    let exit = child.wait().await?;
    let tail = errors.await.unwrap_or_default();
    anyhow::bail!("agy exited with {exit}: {}", shorten(&tail, 800))
}
