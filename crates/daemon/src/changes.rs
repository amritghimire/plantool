use crate::git::{self, FileStat};
use plantool_core::{ChangeReview, Session};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "tool", rename_all = "kebab-case")]
pub enum ChangeTool {
    Difftool { path: PathBuf },
    GitDifftool,
}

impl ChangeTool {
    pub fn name(&self) -> &'static str {
        match self {
            ChangeTool::Difftool { .. } => "difftool",
            ChangeTool::GitDifftool => "git-difftool",
        }
    }
}

pub fn detect_change_tool() -> ChangeTool {
    if let Some(p) = std::env::var_os("PLANTOOL_DIFFTOOL_PATH") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return ChangeTool::Difftool { path: p };
        }
    }
    match which::which("difftool") {
        Ok(p) => ChangeTool::Difftool { path: p },
        Err(_) => ChangeTool::GitDifftool,
    }
}

pub fn resolve_tool(session: &Session) -> Option<ChangeTool> {
    let selected = session
        .difftool
        .clone()
        .or_else(|| git::git(session.cwd(), &["config", "--get", "plantool.difftool"]).ok());
    match selected.as_deref() {
        Some("built-in") => None,
        Some("difftool") => match detect_change_tool() {
            tool @ ChangeTool::Difftool { .. } => Some(tool),
            _ => None,
        },
        Some("git-difftool") => git::git(session.cwd(), &["config", "--get", "diff.tool"])
            .ok()
            .filter(|s| !s.is_empty())
            .map(|_| ChangeTool::GitDifftool),
        _ => Some(detect_change_tool()),
    }
}

/// Which slice of the implementation a change view covers: the current milestone in
/// step-by-step mode, or everything against the session base.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChangeScope {
    #[default]
    Step,
    All,
}

/// The resolved diff window for one scope.
#[derive(Debug, Clone)]
pub struct Window {
    pub scope: ChangeScope,
    pub base: String,
    pub label: String,
    pub step_available: bool,
    pub review: Option<ChangeReview>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Changes {
    pub tool: &'static str,
    pub scope: ChangeScope,
    pub base: String,
    pub label: String,
    pub step_available: bool,
    pub stat: Vec<FileStat>,
    pub review: Option<ChangeReview>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

pub fn stat(session: &Session, window: &Window) -> Changes {
    let tool = resolve_tool(session);
    let (stat, mut message) = match git::diff_numstat(session.cwd(), &window.base) {
        Ok(s) => (s, None),
        Err(e) => (Vec::new(), Some(e.to_string())),
    };
    if tool.is_none() && message.is_none() {
        message = Some(if session.difftool.as_deref() == Some("built-in") {
            "Using the built-in diff and session comments.".into()
        } else {
            "The selected diff tool is unavailable. Use the built-in diff, install the tool, or choose another tool in Where.".into()
        });
    }
    Changes {
        tool: tool.as_ref().map_or("none", ChangeTool::name),
        scope: window.scope,
        base: window.base.clone(),
        label: window.label.clone(),
        step_available: window.step_available,
        stat,
        review: window.review.clone(),
        message,
    }
}

pub fn open_url(url: &str) {
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = Command::new("cmd");
        c.args(["/C", "start", "", url]);
        c
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    let _ = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Open an existing difftool review from the daemon: refresh its diff, then let difftool open the
/// browser itself so the page never navigates cross-origin. Returns false when the review is gone.
fn reopen_difftool(path: &PathBuf, review: &str) -> bool {
    let includes_new_files = Command::new(path)
        .args(["review", "get", "--review", review, "--stat"])
        .stdin(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| serde_json::from_slice::<serde_json::Value>(&output.stdout).ok())
        .and_then(|value| value.get("target")?.get("includeUntracked")?.as_bool())
        .unwrap_or(false);
    if !includes_new_files {
        return false;
    }
    let refreshed = Command::new(path)
        .arg("refresh")
        .arg(review)
        .stdin(Stdio::null())
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !refreshed {
        return false;
    }
    Command::new(path)
        .arg("open")
        .arg(review)
        .stdin(Stdio::null())
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn replace_design_doc(path: &PathBuf, review: &str, doc: &std::path::Path) {
    if let Some(name) = doc.file_name() {
        let _ = Command::new(path)
            .args(["review", "design", "rm", "--review", review, "--name"])
            .arg(name)
            .stdin(Stdio::null())
            .output();
    }
    let _ = Command::new(path)
        .args(["review", "design", "add", "--review", review, "--file"])
        .arg(doc)
        .stdin(Stdio::null())
        .output();
}

fn matching_target(
    target: Option<&plantool_core::ReviewTarget>,
    cwd: &std::path::Path,
    base: &str,
    executable: &std::path::Path,
) -> bool {
    target.is_some_and(|target| {
        target.workspace == cwd && target.base == base && target.executable == executable
    })
}

pub fn open_review(
    session: &Session,
    base: &str,
    plan_path: Option<PathBuf>,
    existing: Option<&ChangeReview>,
) -> anyhow::Result<(ChangeReview, Option<String>)> {
    let cwd = session.cwd().clone();
    match resolve_tool(session).ok_or_else(|| {
        anyhow::anyhow!("The selected diff tool is unavailable or built-in. Use the Changes tab.")
    })? {
        ChangeTool::Difftool { path } => {
            if let Some(ChangeReview::Difftool {
                url,
                review: Some(review),
                target,
                ..
            }) = existing
            {
                if matching_target(target.as_ref(), &cwd, base, &path)
                    && reopen_difftool(&path, review)
                {
                    return Ok((
                        ChangeReview::Difftool {
                            url: url.clone(),
                            review: Some(review.clone()),
                            opened_at: plantool_core::now(),
                            target: target.clone(),
                        },
                        Some("refreshed the existing difftool review and opened it".into()),
                    ));
                }
            }
            let commit = if base == "HEAD" {
                None
            } else {
                Some(git::commit_base(&cwd, base)?)
            };
            let plan = plan_path.filter(|p| p.is_file());
            let run_diff = |design: Option<&PathBuf>| -> anyhow::Result<(String, String, bool)> {
                let mut cmd = Command::new(&path);
                cmd.arg("diff").arg("-C").arg(&cwd).arg("--untracked");
                match &commit {
                    Some(commit) => cmd.arg(commit),
                    None => cmd.arg("--uncommitted"),
                };
                cmd.arg("--no-open");
                if let Some(p) = design {
                    cmd.arg("--design").arg(p);
                }
                let out = cmd.stdin(Stdio::null()).output()?;
                Ok((
                    String::from_utf8_lossy(&out.stdout).to_string(),
                    String::from_utf8_lossy(&out.stderr).to_string(),
                    out.status.success(),
                ))
            };
            let (mut stdout, mut stderr, mut ok) = run_diff(plan.as_ref())?;
            // The review already holds an older plan.md; open it without the doc, then swap the doc.
            let stale_plan = !ok && plan.is_some() && stderr.contains("already exists");
            if stale_plan {
                (stdout, stderr, ok) = run_diff(None)?;
            }
            if !ok {
                anyhow::bail!(
                    "difftool failed: {}",
                    if stderr.trim().is_empty() {
                        stdout.trim()
                    } else {
                        stderr.trim()
                    }
                );
            }
            let url = stdout
                .split_whitespace()
                .chain(stderr.split_whitespace())
                .find(|w| w.starts_with("http://") || w.starts_with("https://"))
                .map(|w| w.trim_end_matches(['.', ',', ')']).to_string());
            match url {
                Some(url) => {
                    let review = url
                        .split("/r/")
                        .nth(1)
                        .map(|s| s.trim_end_matches('/').to_string());
                    if let (true, Some(r), Some(p)) = (stale_plan, &review, &plan) {
                        replace_design_doc(&path, r, p);
                    }
                    let opened = match &review {
                        Some(r) => Command::new(&path)
                            .arg("open")
                            .arg(r)
                            .stdin(Stdio::null())
                            .output()
                            .map(|o| o.status.success())
                            .unwrap_or(false),
                        None => false,
                    };
                    if !opened {
                        open_url(&url);
                    }
                    Ok((
                        ChangeReview::Difftool {
                            url,
                            review,
                            opened_at: plantool_core::now(),
                            target: Some(plantool_core::ReviewTarget {
                                workspace: cwd.clone(),
                                base: base.to_string(),
                                executable: path.clone(),
                            }),
                        },
                        Some("difftool opened the review in your browser".into()),
                    ))
                }
                None => anyhow::bail!("difftool printed no review URL: {}", stdout.trim()),
            }
        }
        ChangeTool::GitDifftool => {
            let configured = git::git(&cwd, &["config", "--get", "diff.tool"])
                .ok()
                .filter(|s| !s.is_empty());
            if configured.is_none() {
                anyhow::bail!("difftool is not installed and git has no diff.tool configured; set one with `git config --global diff.tool <name>` or install difftool");
            }
            let base = base.to_string();
            let attempt = |dir_diff: bool| -> std::io::Result<std::process::Child> {
                let mut cmd = Command::new("git");
                cmd.arg("-C").arg(&cwd).arg("difftool").arg("--no-prompt");
                if dir_diff {
                    cmd.arg("--dir-diff");
                }
                cmd.arg(&base)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::piped())
                    .spawn()
            };
            let mut child = attempt(true)?;
            std::thread::sleep(std::time::Duration::from_millis(400));
            if let Ok(Some(status)) = child.try_wait() {
                if !status.success() {
                    let _ = attempt(false)?;
                }
            }
            Ok((
                ChangeReview::GitDifftool {
                    opened_at: plantool_core::now(),
                },
                Some(format!(
                    "launched git difftool ({})",
                    configured.unwrap_or_default()
                )),
            ))
        }
    }
}

pub(crate) fn review_executable(review: &ChangeReview) -> anyhow::Result<PathBuf> {
    if let ChangeReview::Difftool {
        target: Some(target),
        ..
    } = review
    {
        return Ok(target.executable.clone());
    }
    match detect_change_tool() {
        ChangeTool::Difftool { path } => Ok(path),
        _ => anyhow::bail!("difftool is no longer available"),
    }
}

pub fn unresolved_human_comments(review: &ChangeReview) -> anyhow::Result<usize> {
    let Some(reference) = (match review {
        ChangeReview::Difftool { review, .. } => review.as_deref(),
        _ => None,
    }) else {
        return Ok(0);
    };
    let path = review_executable(review)?;
    let out = Command::new(path)
        .args([
            "review",
            "comment",
            "list",
            "--review",
            reference,
            "--kind",
            "human",
            "--unresolved",
            "--source",
            "local",
            "--json",
        ])
        .output()?;
    if !out.status.success() {
        anyhow::bail!(
            "could not read difftool comments: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )
    }
    let value: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    Ok(value
        .get("comments")
        .and_then(|v| v.as_array())
        .map_or(0, Vec::len))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn does_not_reopen_a_review_that_excludes_new_files() {
        let tmp = tempfile::tempdir().unwrap();
        let executable = tmp.path().join("difftool");
        let calls = tmp.path().join("calls");
        let log = calls.to_string_lossy();
        std::fs::write(&executable, format!("#!/bin/sh\nif [ \"$1\" = review ]; then printf '%s\\n' '{{\"target\":{{\"includeUntracked\":false}}}}'; exit 0; fi\nprintf '%s\\n' \"$1\" >> '{log}'\n")).unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!reopen_difftool(&executable, "old-review"));
        assert!(!calls.exists());
        let script = std::fs::read_to_string(&executable)
            .unwrap()
            .replace("false", "true");
        std::fs::write(&executable, script).unwrap();
        assert!(reopen_difftool(&executable, "complete-review"));
        assert_eq!(std::fs::read_to_string(calls).unwrap(), "refresh\nopen\n");
    }

    #[test]
    fn review_reuse_requires_the_same_workspace_base_and_executable() {
        let target = plantool_core::ReviewTarget {
            workspace: "/repo/worktree".into(),
            base: "pinned-sha".into(),
            executable: "/tools/difftool".into(),
        };
        let cwd = std::path::Path::new("/repo/worktree");
        let binary = std::path::Path::new("/tools/difftool");
        assert!(matching_target(Some(&target), cwd, "pinned-sha", binary));
        assert!(!matching_target(Some(&target), cwd, "another-sha", binary));
        assert!(!matching_target(
            Some(&target),
            std::path::Path::new("/other"),
            "pinned-sha",
            binary
        ));
        assert!(!matching_target(
            Some(&target),
            cwd,
            "pinned-sha",
            std::path::Path::new("/other/difftool")
        ));
        // Reviews saved by older versions have no trustworthy target metadata.
        assert!(!matching_target(None, cwd, "pinned-sha", binary));
    }
}
