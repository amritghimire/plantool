#![cfg(unix)]

use plantool_core::{PermissionMode, Provider};
use plantool_daemon::providers::{self, ProviderEvent, RunInput, RunOptions};
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use tokio::sync::mpsc;

const FAKE_AGY: &str = r#"#!/usr/bin/env python3
import sys,json
def out(v): print(json.dumps(v),flush=True)
def update(**u): out({'method':'session/update','params':{'sessionId':'s1','update':u}})
prompt=None
for line in sys.stdin:
 v=json.loads(line); m=v.get('method'); p=v.get('params',{})
 open('calls','a').write(json.dumps(v)+'\n')
 if m=='session/new': out({'id':v['id'],'result':{'sessionId':'s1'}})
 elif m=='session/set_model' and p['modelId']=='nope': out({'id':v['id'],'error':{'message':'Unknown model ID: nope'}})
 elif m=='session/prompt':
  prompt=v['id']; text=p['prompt'][0]['text']
  update(sessionUpdate='agent_message_chunk',messageId='m1',content={'type':'text','text':'work'})
  update(sessionUpdate='agent_message_chunk',messageId='m1',content={'type':'text','text':'ing'})
  if text=='hang': continue
  tool={'toolCallId':'c1','kind':'execute','title':'touch x','rawInput':{'CommandLine':'touch x'}}
  update(sessionUpdate='tool_call',**tool)
  out({'id':'p1','method':'session/request_permission','params':{'toolCall':tool,'options':[{'optionId':'yes','name':'Allow','kind':'allow_once'},{'optionId':'no','name':'Deny','kind':'reject_once'}]}})
  if text=='drop': out({'id':prompt,'result':{'stopReason':'end_turn'}})
 elif m=='session/cancel': out({'id':prompt,'result':{'stopReason':'cancelled'}})
 elif m is None:
  update(sessionUpdate='tool_call_update',toolCallId='c1',status='completed',content=[{'type':'content','content':{'type':'text','text':'ran'}}])
  update(sessionUpdate='agent_message_chunk',messageId='m2',content={'type':'text','text':v['result']['outcome']['optionId']})
  out({'id':prompt,'result':{'stopReason':'end_turn'}})
 else: out({'id':v['id'],'result':{}})
"#;

struct Run {
    input: mpsc::Sender<RunInput>,
    events: mpsc::Receiver<ProviderEvent>,
    task: tokio::task::JoinHandle<anyhow::Result<()>>,
}

fn start(dir: &Path, change: impl FnOnce(&mut RunOptions)) -> Run {
    let script = dir.join("agy");
    std::fs::write(&script, FAKE_AGY).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut opts = RunOptions {
        cwd: dir.to_path_buf(),
        prompt: "go".into(),
        model: Some("gemini".into()),
        effort: None,
        resume: None,
        executable: Some(script),
        writable_roots: vec![dir.to_path_buf()],
        permission_mode: PermissionMode::Ask,
    };
    change(&mut opts);
    let (input, rx) = mpsc::channel(8);
    let (sink, events) = mpsc::channel(64);
    let task = tokio::spawn(providers::run_provider(Provider::Agy, opts, rx, sink));
    Run {
        input,
        events,
        task,
    }
}

impl Run {
    async fn until(&mut self, done: impl Fn(&ProviderEvent) -> bool) -> Vec<ProviderEvent> {
        tokio::time::timeout(std::time::Duration::from_secs(20), async {
            let mut seen = Vec::new();
            while let Some(event) = self.events.recv().await {
                let stop = done(&event);
                seen.push(event);
                if stop {
                    return seen;
                }
            }
            panic!("provider stopped early: {seen:?}");
        })
        .await
        .expect("provider timed out")
    }

    async fn stop(self) {
        self.input.send(RunInput::Stop).await.unwrap();
        self.task.await.unwrap().unwrap();
    }
}

fn turn_done(e: &ProviderEvent) -> bool {
    matches!(e, ProviderEvent::TurnCompleted { status, error: None, .. } if status == "completed")
}

fn replies(events: &[ProviderEvent]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|e| match e {
            ProviderEvent::Message { role, content, .. } if role == "assistant" => {
                Some(content.as_str())
            }
            _ => None,
        })
        .collect()
}

fn calls(dir: &Path, method: &str) -> Vec<Value> {
    std::fs::read_to_string(dir.join("calls"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|v| v["method"] == method)
        .collect()
}

#[tokio::test]
async fn asks_for_permission_and_sends_the_answer_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut run = start(dir.path(), |_| {});
    let asked = run
        .until(|e| matches!(e, ProviderEvent::Permission { .. }))
        .await;
    assert_eq!(replies(&asked), ["working"]);
    let Some(ProviderEvent::Permission {
        request_id,
        kind,
        detail,
        ..
    }) = asked.last()
    else {
        unreachable!()
    };
    assert_eq!(
        (kind.as_str(), detail.as_deref()),
        ("command", Some("touch x"))
    );
    run.input
        .send(RunInput::Permission {
            request_id: request_id.clone(),
            decision: "deny".into(),
        })
        .await
        .unwrap();
    let rest = run.until(turn_done).await;
    assert_eq!(replies(&rest), ["no"]);
    assert_eq!(
        calls(dir.path(), "session/set_mode")[0]["params"]["modeId"],
        "default"
    );
    assert!(rest.iter().any(|e| matches!(e, ProviderEvent::ActivityComplete { output, .. } if output.as_deref() == Some("ran"))));
    run.stop().await;
}

#[tokio::test]
async fn allow_all_answers_requests_itself_and_delivers_images() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("attachments")).unwrap();
    let image = dir.path().join("attachments/image.png");
    std::fs::write(&image, b"\x89PNG\r\n\x1a\nfixture").unwrap();
    let mut run = start(dir.path(), |opts| {
        opts.permission_mode = PermissionMode::AllowAll;
        opts.resume = Some("s1".into());
        opts.prompt = format!("Attached file: {}", image.display());
    });
    let events = run.until(turn_done).await;
    assert_eq!(replies(&events), ["working", "yes"]);
    assert!(!events
        .iter()
        .any(|e| matches!(e, ProviderEvent::Permission { .. })));
    run.stop().await;
    assert_eq!(
        calls(dir.path(), "session/resume")[0]["params"]["sessionId"],
        "s1"
    );
    assert_eq!(
        calls(dir.path(), "session/set_mode")[0]["params"]["modeId"],
        "auto"
    );
    let prompt = &calls(dir.path(), "session/prompt")[0]["params"]["prompt"];
    assert_eq!(prompt[1]["mimeType"], "image/png");
}

#[tokio::test]
async fn a_request_left_open_is_resolved_when_the_turn_ends() {
    let dir = tempfile::tempdir().unwrap();
    let mut run = start(dir.path(), |opts| opts.prompt = "drop".into());
    let events = run.until(turn_done).await;
    assert!(events
        .iter()
        .any(|e| matches!(e, ProviderEvent::RequestResolved { .. })));
    run.stop().await;
}

#[tokio::test]
async fn stop_cancels_the_running_turn() {
    let dir = tempfile::tempdir().unwrap();
    let mut run = start(dir.path(), |opts| opts.prompt = "hang".into());
    run.until(|e| matches!(e, ProviderEvent::TextDelta { .. }))
        .await;
    run.stop().await;
    assert_eq!(calls(dir.path(), "session/cancel").len(), 1);
}

#[tokio::test]
async fn an_unknown_model_fails_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let run = start(dir.path(), |opts| opts.model = Some("nope".into()));
    let error = run.task.await.unwrap().unwrap_err().to_string();
    assert!(error.contains("Unknown model ID: nope"), "{error}");
}
