import { useEffect, useState } from "react";
import { api } from "../api";
import type { ApprovalRequest } from "../types";
import { AppIcon, EngineBadge } from "./Icons";
import { SqlView } from "./SqlView";

/**
 * The window that asks whether a query from the 1client command may run, like 1Password's: who
 * asks, the connection, the database and the query. Touch ID is a native view the app places in
 * the bottom right corner (`.approve-touch` keeps that spot free).
 */
export function ApprovalPanel({ label }: { label: string }) {
  const [request, setRequest] = useState<ApprovalRequest | null>(null);
  const [expanded, setExpanded] = useState(false);
  useEffect(() => {
    api.approvalRequest(label).then(setRequest).catch(() => {});
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && api.denyApproval(label);
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [label]);
  if (!request) return <div className="approve" />;
  const engine = request.engine === "MySQL" ? "mysql" : "postgres";

  return (
    <div className={`approve${expanded ? " expanded" : ""}`} data-tauri-drag-region>
      <h1 className="approve-title">Authorize Access for 1Client</h1>
      <div className="approve-apps" aria-hidden>
        {request.requesterIcon ? (
          <img className="approve-app" src={request.requesterIcon} alt="" />
        ) : (
          <span className="approve-app approve-terminal">&gt;_</span>
        )}
        <span className="approve-link">
          <span className="approve-check">✓</span>
        </span>
        <AppIcon size={64} />
      </div>
      <p className="approve-ask">
        Allow <b>{request.requester ?? "the command line"}</b> to run a query on <b>{request.connection}</b>
      </p>
      <div className="approve-box">
        <div className="approve-place">
          <EngineBadge engine={engine} size={22} />
          <b className="ellipsis">{request.connection}</b>
          <span className="muted ellipsis">
            {[request.database, request.engine, request.environment].filter(Boolean).join(" · ")}
          </span>
        </div>
        <SqlView sql={request.sql} engine={engine} onOpen={setExpanded} />
      </div>
      <div className="approve-foot">
        <button className="btn" onClick={() => api.denyApproval(label)}>
          Deny
        </button>
        <div className="grow" />
        <span>
          Authorize with <b>Touch ID</b>
        </span>
        <span className="approve-touch" />
      </div>
    </div>
  );
}
