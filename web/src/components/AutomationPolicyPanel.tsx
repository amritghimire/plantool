import { useEffect, useState } from "react";
import { api, type AutomationAuthorization } from "../api";

export function AutomationPolicyPanel({ sessionKey, planSha }: { sessionKey: string; planSha: string }) {
  const [authority, setAuthority] = useState<AutomationAuthorization | null>(null);
  const [actorId, setActorId] = useState("agentic-os");
  const [label, setLabel] = useState("Agentic OS bounded plan approval");
  const [credential, setCredential] = useState<string | null>(null);
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let cancelled = false;
    void api.automationAuthorization(sessionKey).then(value => {
      if (cancelled) return;
      setAuthority(value);
      if (value.policy) { setActorId(value.policy.actor_id); setLabel(value.policy.label); }
    }).catch((error: Error) => { if (!cancelled) setNotice(error.message); });
    return () => { cancelled = true; };
  }, [sessionKey, planSha]);
  async function save(enabled: boolean) {
    if (busy) return;
    setBusy(true); setCredential(null); setNotice("Saving scoped policy…");
    try {
      const result = await api.automationPolicy(sessionKey, {expected_revision: authority?.policy?.revision ?? 0, actor_id: !enabled && authority?.policy ? authority.policy.actor_id : actorId, label: !enabled && authority?.policy ? authority.policy.label : label, external_owner: "agentic-os", enabled});
      setCredential(result.credential);
      setAuthority(await api.automationAuthorization(sessionKey));
      setNotice(enabled ? "Policy saved. Copy the new credential once into Agentic OS. Previous credentials no longer work." : "Policy revoked. External execution ownership remains reserved; hosted agents stay disabled.");
    } catch (error) { setNotice(error instanceof Error ? error.message : "Policy could not be saved."); }
    finally { setBusy(false); }
  }
  return <details className="plan-revisions" aria-label="Automation policy" onToggle={event => { if (!event.currentTarget.open) setCredential(null); }}>
    <summary>Automation policy</summary>
    <p>Grant a named actor permission to approve exact plan revisions in this session. Owner blockers still apply. Ordinary human approval stays available. Agentic OS owns execution; this grant disables Plantool-hosted agent runs.</p>
    <p>Permission: approve-plan · External owner: agentic-os · Policy revision: {authority?.policy?.revision ?? 0} · Status: {authority?.policy ? (authority.policy.enabled ? "Enabled" : "Revoked") : "Not configured"}</p>
    <form onSubmit={event => { event.preventDefault(); void save(true); }}>
      <fieldset disabled={busy}>
        <label htmlFor="automation-actor">Automation actor name</label>
        <input id="automation-actor" value={actorId} maxLength={64} required onChange={event => setActorId(event.target.value)} />
        <label htmlFor="automation-label">Automation policy label</label>
        <input id="automation-label" value={label} maxLength={120} required onChange={event => setLabel(event.target.value)} />
        <div className="revision-actions"><button type="submit">Grant scoped automation policy</button><button type="button" disabled={!authority?.policy?.enabled} onClick={() => void save(false)}>Revoke automation policy</button></div>
      </fieldset>
    </form>
    <p role="status">{notice}</p>
    {credential && <div>
      <label htmlFor="automation-credential">New automation credential</label>
      <input id="automation-credential" type="password" readOnly autoComplete="off" value={credential} />
      <p>Shown once. Keep it private; it is cleared when this view closes or the policy is changed.</p>
      <button type="button" onClick={() => { if (!navigator.clipboard) {setNotice("Clipboard unavailable. Copy the credential manually before clearing it."); return;} void navigator.clipboard.writeText(credential).then(() => {setCredential(null); setNotice("Credential copied and cleared.");}).catch(() => setNotice("Clipboard unavailable. Copy the credential manually before clearing it.")); }}>Copy automation credential</button>
      <button type="button" onClick={() => setCredential(null)}>Clear credential</button>
    </div>}
    <button type="button" onClick={() => { void api.automationAuthorization(sessionKey).then(setAuthority).catch((error: Error) => setNotice(error.message)); }}>Refresh plan authorization</button>
    {authority?.approval && <p>Authorized by automation actor {authority.approval.actor_id} · {authority.approval.policy_label} · revision {authority.approval.policy_revision}. Plan <span style={{overflowWrap: "anywhere"}}>{authority.approval.plan_sha}</span>.</p>}
    {authority && <p>{authority.ready_to_implement ? "Exact plan authorization is current." : authority.reasons.join("; ")}</p>}
  </details>;
}
