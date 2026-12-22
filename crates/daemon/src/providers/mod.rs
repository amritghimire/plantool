pub mod agy;
pub mod attachments;
pub mod claude;
pub mod codex;
pub mod copilot;
pub mod opencode;
pub mod t3;

use plantool_core::{PermissionMode, Provider};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionOption {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InputQuestion {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ProviderEvent {
    Message {
        id: String,
        role: String,
        content: String,
    },
    TextDelta {
        delta: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        segment: Option<String>,
    },
    ActivityStart {
        id: String,
        kind: String,
        title: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    ActivityOutput {
        id: String,
        delta: String,
    },
    ActivityComplete {
        id: String,
        status: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        output: Option<String>,
    },
    Permission {
        request_id: String,
        kind: String,
        title: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
        options: Vec<PermissionOption>,
    },
    InputRequest {
        request_id: String,
        title: String,
        questions: Vec<InputQuestion>,
    },
    RequestResolved {
        request_id: String,
    },
    TurnStarted {
        turn_id: String,
    },
    TurnCompleted {
        turn_id: String,
        status: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    ProviderSession {
        session_id: String,
    },
    Status {
        label: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    Raw {
        line: String,
    },
}

#[derive(Debug, Clone)]
pub enum RunInput {
    Text(String),
    Permission {
        request_id: String,
        decision: String,
    },
    Input {
        request_id: String,
        answers: BTreeMap<String, String>,
    },
    PermissionMode(PermissionMode),
    Stop,
}

#[derive(Debug, Clone)]
pub struct RunOptions {
    pub cwd: PathBuf,
    pub prompt: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub resume: Option<String>,
    pub executable: Option<PathBuf>,
    pub writable_roots: Vec<PathBuf>,
    pub permission_mode: PermissionMode,
}

pub type EventSink = mpsc::Sender<ProviderEvent>;

pub async fn emit(sink: &EventSink, ev: ProviderEvent) {
    let _ = sink.send(ev).await;
}

pub async fn run_provider(
    provider: Provider,
    opts: RunOptions,
    input: mpsc::Receiver<RunInput>,
    sink: EventSink,
) -> anyhow::Result<()> {
    match provider {
        Provider::Claude => claude::run(opts, input, sink).await,
        Provider::Codex => codex::run(opts, input, sink).await,
        Provider::Agy => agy::run(opts, input, sink).await,
        Provider::Copilot => copilot::run(opts, input, sink).await,
        Provider::Ollama => opencode::run(opts, input, sink).await,
        Provider::T3 => t3::run(opts, input, sink).await,
        Provider::Opencode => anyhow::bail!("the opencode provider is not available in this build yet; run opencode in your terminal with `plantool skill`"),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ProviderInfo {
    pub id: &'static str,
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub models: Vec<ModelOption>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelOption {
    pub id: String,
    pub label: String,
}

pub fn executable_for(provider: Provider) -> Option<PathBuf> {
    let var = match provider {
        Provider::Claude => "PLANTOOL_CLAUDE_PATH",
        Provider::Codex => "PLANTOOL_CODEX_PATH",
        Provider::Agy => "PLANTOOL_AGY_PATH",
        Provider::Copilot => "PLANTOOL_COPILOT_PATH",
        Provider::Ollama => "PLANTOOL_OPENCODE_PATH",
        Provider::Opencode => "PLANTOOL_OPENCODE_PATH",
        Provider::T3 => "PLANTOOL_T3_PATH",
    };
    if let Some(p) = std::env::var_os(var) {
        return Some(PathBuf::from(p));
    }
    which::which(if provider == Provider::Ollama {
        "opencode"
    } else {
        provider.as_str()
    })
    .ok()
    .or_else(|| {
        // The T3 Code installer puts its launcher here without touching PATH.
        let home = std::env::var_os("HOME").filter(|_| provider == Provider::T3)?;
        Some(PathBuf::from(home).join(".t3/bin/t3")).filter(|p| p.is_file())
    })
}

fn probe_version(exe: &std::path::Path) -> Result<String, String> {
    let out = cli_output(exe, &["--version"], CLI_TIMEOUT)?;
    Ok(out.lines().next().unwrap_or("").trim().to_string())
}

const CLI_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

fn cli_output(
    exe: &std::path::Path,
    args: &[&str],
    timeout: std::time::Duration,
) -> Result<String, String> {
    let mut child = std::process::Command::new(exe)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    // Drain stdout while waiting: a full pipe would keep the CLI from exiting.
    let mut stdout = child.stdout.take().ok_or("no stdout")?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        std::io::Read::read_to_end(&mut stdout, &mut buf).map(|_| buf)
    });
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(
                    "The CLI did not answer in time. Check the CLI in your terminal, then Re-check."
                        .into(),
                );
            }
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let stdout = reader
        .join()
        .map_err(|_| "could not read CLI output")?
        .map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&stdout).into_owned())
}

// shortcut: Copilot has no models command, so this reads the list in `copilot help config`.
// Replace once the CLI has one.
fn copilot_models(help: &str) -> Vec<ModelOption> {
    help.lines()
        .skip_while(|line| !line.trim_start().starts_with("`model`:"))
        .skip(1)
        .map_while(|line| line.trim().strip_prefix("- \"")?.strip_suffix('"'))
        .map(|id| ModelOption {
            id: id.into(),
            label: id.into(),
        })
        .collect()
}

fn probe_auth(provider: Provider, executable: &std::path::Path) -> Result<bool, String> {
    let args: &[&str] = match provider {
        Provider::Claude => &["auth", "status", "--json"],
        Provider::Codex => &["login", "status"],
        Provider::T3 => &["thread", "list", "--json"],
        Provider::Copilot => {
            if ["COPILOT_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"]
                .iter()
                .any(|key| std::env::var_os(key).is_some_and(|v| !v.is_empty()))
            {
                return Ok(true);
            }
            return Err("Installed. Copilot has no status command; use `copilot login` to check sign-in before starting.".into());
        }
        _ => return Ok(true),
    };
    let mut child = std::process::Command::new(executable)
        .args(args)
        .stdin(std::process::Stdio::null())
        // Unread output past the pipe buffer blocks the child; `t3 thread list` can be ~100 KB.
        .stdout(if provider == Provider::Claude {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let output = child.wait_with_output().map_err(|e| e.to_string())?;
                if provider == Provider::T3 {
                    // `thread list` is scoped to the cwd's project; the daemon's cwd usually isn't one.
                    return Ok(status.success()
                        || String::from_utf8_lossy(&output.stderr)
                            .contains("No T3 Code project matches"));
                }
                if provider == Provider::Claude {
                    let value: serde_json::Value = serde_json::from_slice(&output.stdout)
                        .map_err(|_| "Could not read Claude sign-in status".to_string())?;
                    return value
                        .get("loggedIn")
                        .and_then(|v| v.as_bool())
                        .ok_or_else(|| "Claude did not report sign-in status".into());
                }
                return Ok(status.success());
            }
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(
                    "Sign-in check timed out. Re-check or use the CLI in your terminal.".into(),
                );
            }
        }
    }
}

pub fn discover() -> Vec<ProviderInfo> {
    // Each check waits on a CLI, so run them side by side.
    std::thread::scope(|scope| {
        let checks: Vec<_> = PROVIDERS
            .into_iter()
            .map(|p| scope.spawn(move || inspect(p)))
            .collect();
        checks
            .into_iter()
            .filter_map(|check| check.join().ok().flatten())
            .collect()
    })
}

const PROVIDERS: [Provider; 7] = [
    Provider::Claude,
    Provider::Codex,
    Provider::Agy,
    Provider::Copilot,
    Provider::Ollama,
    Provider::Opencode,
    Provider::T3,
];

fn inspect(p: Provider) -> Option<ProviderInfo> {
    let id = p.as_str();
    // T3 is an opt-in integration: hide it instead of listing it as missing.
    if p == Provider::T3 && executable_for(p).is_none() {
        return None;
    }
    let models = match p {
        // Claude Code resolves these aliases to the latest version of each model.
        Provider::Claude => [
            ("fable", "Fable (latest)"),
            ("opus", "Opus (latest)"),
            ("sonnet", "Sonnet (latest)"),
            ("haiku", "Haiku (latest)"),
        ]
        .into_iter()
        .map(|(id, label)| ModelOption {
            id: id.into(),
            label: label.into(),
        })
        .collect(),
        Provider::Codex => codex::models(),
        Provider::Copilot => executable_for(p)
            .and_then(|exe| cli_output(&exe, &["help", "config"], CLI_TIMEOUT).ok())
            .map(|help| copilot_models(&help))
            .unwrap_or_default(),
        Provider::T3 => t3::models(),
        _ => Vec::new(),
    };
    if p == Provider::Ollama {
        let endpoint = ollama_base_url();
        let server = ollama_models();
        let opencode = executable_for(p).and_then(|exe| probe_version(&exe).ok());
        return Some(match (server, opencode) {
            (Ok(models), Some(version)) if !models.is_empty() => ProviderInfo {
                id,
                available: true,
                version: Some(version),
                error: None,
                models,
            },
            (Ok(_), Some(version)) => ProviderInfo {
                id,
                available: false,
                version: Some(version),
                error: Some(
                    "No Ollama models are installed. Pull a model with `ollama pull <model>`."
                        .into(),
                ),
                models: Vec::new(),
            },
            (Err(error), _) => ProviderInfo {
                id,
                available: false,
                version: None,
                error: Some(format!("Ollama is unavailable at {endpoint}: {error}")),
                models: Vec::new(),
            },
            (_, None) => ProviderInfo {
                id,
                available: false,
                version: None,
                error: Some("OpenCode CLI is required for Ollama hosted runs".into()),
                models: Vec::new(),
            },
        });
    }
    let mut info = match executable_for(p) {
        None => ProviderInfo {
            id,
            available: false,
            version: None,
            error: Some(format!("{id} is not on PATH")),
            models,
        },
        Some(exe) => match probe_version(&exe) {
            Ok(v) => ProviderInfo {
                id,
                available: p != Provider::Opencode,
                version: Some(v),
                error: if p == Provider::Opencode {
                    Some("opencode hosting is not available yet; use it from your terminal with `plantool skill`".into())
                } else {
                    None
                },
                models,
            },
            Err(e) => ProviderInfo {
                id,
                available: false,
                version: None,
                error: Some(e),
                models,
            },
        },
    };
    if info.available {
        if let Some(executable) = executable_for(p) {
            let signed_in = if p == Provider::Agy {
                // Listing models needs a sign-in, so it answers both questions.
                agy::models(&executable).map(|models| {
                    info.models = models;
                    true
                })
            } else {
                probe_auth(p, &executable)
            };
            match signed_in {
                Ok(true) => {}
                Ok(false) if p == Provider::T3 => {
                    info.available = false;
                    info.error =
                        Some("T3 Code is not running. Open T3 Code, then Re-check.".into());
                }
                Ok(false) => {
                    info.available = false;
                    info.error = Some(format!(
                        "Not signed in. Run `{id} {}login` and Re-check.",
                        if p == Provider::Claude { "auth " } else { "" }
                    ));
                }
                Err(error) => {
                    info.error = Some(error);
                    if p != Provider::Copilot {
                        info.available = false;
                    }
                }
            }
        }
    }
    Some(info)
}

pub fn ollama_base_url() -> String {
    let host = std::env::var("OLLAMA_HOST").unwrap_or_else(|_| "http://127.0.0.1:11434".into());
    let host = host.trim_end_matches('/');
    if host.starts_with("http://") || host.starts_with("https://") {
        host.to_string()
    } else {
        format!("http://{host}")
    }
}

pub fn ollama_models() -> Result<Vec<ModelOption>, String> {
    let response = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(2))
        .build()
        .map_err(|e| e.to_string())?
        .get(format!("{}/api/tags", ollama_base_url()))
        .send()
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    let value: serde_json::Value = response.json().map_err(|e| e.to_string())?;
    let models = value
        .get("models")
        .and_then(|v| v.as_array())
        .ok_or("Ollama returned no model list")?;
    Ok(models
        .iter()
        .filter_map(|v| v.get("name").and_then(|n| n.as_str()))
        .map(|name| ModelOption {
            id: name.into(),
            label: name.into(),
        })
        .collect())
}

pub fn summarize_input(tool: &str, input: &serde_json::Value) -> String {
    let pick = |k: &str| input.get(k).and_then(|v| v.as_str()).map(|s| s.to_string());
    match tool {
        "Bash" => pick("description")
            .or_else(|| pick("command"))
            .unwrap_or_default(),
        "Read" | "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => pick("file_path")
            .or_else(|| pick("notebook_path"))
            .unwrap_or_default(),
        "Glob" | "Grep" => pick("pattern").unwrap_or_default(),
        "WebFetch" => pick("url").unwrap_or_default(),
        "WebSearch" => pick("query").unwrap_or_default(),
        "Task" | "Agent" => pick("description").unwrap_or_default(),
        _ => {
            let s = input.to_string();
            if s.len() > 120 {
                format!("{}…", &s[..120])
            } else {
                s
            }
        }
    }
}

pub fn shorten(s: &str, max: usize) -> String {
    let mut out: String = s.chars().take(max).collect();
    if s.chars().count() > max {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn reads_cli_output_larger_than_a_pipe() {
        let out = cli_output(
            std::path::Path::new("/bin/sh"),
            &["-c", "head -c 200000 /dev/zero | tr '\\0' x"],
            CLI_TIMEOUT,
        );
        assert_eq!(out.unwrap().len(), 200_000);
    }

    #[test]
    fn reads_only_the_model_list_from_copilot_help() {
        let help = "  `mode`: mode.\n    - \"plan\"\n\n  `model`: AI model.\n    - \"claude-a\"\n    - \"gpt-b\"\n\n  `theme`: theme.\n    - \"dark\"\n";
        let ids: Vec<_> = copilot_models(help).into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["claude-a", "gpt-b"]);
        assert!(copilot_models("no list here").is_empty());
    }
}
