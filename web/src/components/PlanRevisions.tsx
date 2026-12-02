import { revisionDiff } from "../lib/revisionDiff";
import { DiffBlock } from "./ChangesTab";
import { useEffect, useState } from "react";
import { api } from "../api";
import type { DocResponse } from "../types";

export function PlanRevisions({ sessionKey, sha, approvedSha, content }: { sessionKey: string; sha: string; approvedSha?: string; content: string }) {
  const [revisions, setRevisions] = useState<{ approved: DocResponse | null; viewed: DocResponse | null; change: string | null; pending: boolean } | null>(null);
  const [compare, setCompare] = useState<"approved" | "viewed" | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let cancelled = false;
    void api.planRevisions(sessionKey).then((r) => { if (!cancelled) setRevisions(r); }).catch((e: Error) => { if (!cancelled) setError(e.message); });
    return () => { cancelled = true; };
  }, [sessionKey, sha, approvedSha]);
  const compares = (["approved", "viewed"] as const).filter((key) => revisions?.[key]);
  return <section className="plan-revisions" aria-label="Plan revisions">
    {error && <p role="alert">{error}</p>}
    {revisions?.change === "small-edit" && <p className="revision-note">Small edits since approval. Task scope is unchanged.</p>}
    <div className="revision-actions">
      {compares.map((key) => <button className="link" type="button" key={key} aria-pressed={compare === key} onClick={() => setCompare(compare === key ? null : key)}>Compare with {key === "viewed" ? "last viewed" : "approved"} revision</button>)}
      <button className="link" type="button" onClick={() => void api.markViewed(sessionKey, "plan", sha).then(() => setRevisions((r) => r ? { ...r, viewed: null } : r)).catch((e: Error) => setError(e.message))}>Mark this revision reviewed</button>
    </div>
    {compare && revisions?.[compare] && <RevisionComparison label={compare === "viewed" ? "Last viewed" : "Approved"} diff={revisionDiff(revisions[compare]?.content ?? "", content)} />}
  </section>;
}

function RevisionComparison({ label, diff }: { label: string; diff: string }) {
  return <div className="revision-comparison">
    <h4>{label} plan → current</h4>
    {diff ? <DiffBlock diff={{ path: "plan.md", diff, truncated: false }} /> : <p className="muted">No changes since this revision.</p>}
  </div>;
}
