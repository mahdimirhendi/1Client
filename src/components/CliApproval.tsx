import { useEffect, useState } from "react";
import { create } from "zustand";
import { api } from "../api";
import type { ApprovalRequest } from "../types";

/** Queries from the 1client command waiting for an answer, oldest first. */
export const useApprovals = create<{ queue: ApprovalRequest[] }>(() => ({ queue: [] }));

export const approvalAsked = (r: ApprovalRequest) => useApprovals.setState((s) => ({ queue: [...s.queue, r] }));
export const approvalClosed = (id: string) => useApprovals.setState((s) => ({ queue: s.queue.filter((r) => r.id !== id) }));

/**
 * Shown when a connection set to "Ask each time" gets a query from the command line. Allow asks
 * for Touch ID or the Mac password; until that succeeds the query waits.
 */
export function CliApproval() {
  const request = useApprovals((s) => s.queue[0]);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  useEffect(() => setFailed(false), [request?.id]);
  if (!request) return null;

  // Clicks wait for Touch ID instead of disabling the buttons, which would lose the focus.
  const answer = async (allow: boolean) => {
    if (busy) return;
    setBusy(true);
    const allowed = await api.answerApproval(request.id, allow).catch(() => false);
    setBusy(false);
    if (allow && !allowed) return setFailed(true);
    approvalClosed(request.id);
  };

  return (
    <div className="sheet-backdrop" onKeyDown={(e) => e.key === "Escape" && answer(false)}>
      <div className="sheet alert" role="alertdialog" aria-labelledby="cli-approval-title">
        <div id="cli-approval-title" className="sheet-title">
          Run this query from the command line?
        </div>
        <p className="muted">
          The 1client command wants to run it on <b>{request.connection}</b>
          {request.database && ` (${request.database})`}. Allow asks for Touch ID or your Mac password.
        </p>
        <pre className="confirm-sql mono">{request.sql.trim()}</pre>
        {failed && <p className="error-text small">Not confirmed, so it hasn't run. Allow to try again, or Deny.</p>}
        <div className="sheet-foot plain">
          <div className="grow" />
          <button className="btn" onClick={() => answer(false)} aria-busy={busy} autoFocus>
            Deny
          </button>
          <button className="btn primary" onClick={() => answer(true)} aria-busy={busy}>
            {busy ? "Confirming…" : "Allow"}
          </button>
        </div>
      </div>
    </div>
  );
}
