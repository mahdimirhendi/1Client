import { useVirtualizer } from "@tanstack/react-virtual";
import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api";
import { NUMERIC_TYPE } from "../lib/sort";
import { isWrite, splitStatements } from "../lib/sql";
import type { ApprovalRequest, ApprovalStage, ResultSet } from "../types";
import { AppIcon, EngineBadge } from "./Icons";
import { columnWidths, ROW_H } from "./Results";
import { SqlView } from "./SqlView";

/** Touch ID allows the query; after Show Data First it shows the data, then sends it. */
type Stage = "ask" | "show" | "running" | "shown";
type Shown = Extract<ApprovalStage, { stage: "shown" }>;

/**
 * The window that asks whether a query from the 1client command may run, like 1Password's: who
 * asks, the connection, the database and the query. Touch ID is a native view the app places in
 * the bottom right corner (`.approve-touch` keeps that spot free).
 */
export function ApprovalPanel({ label }: { label: string }) {
  const [request, setRequest] = useState<ApprovalRequest | null>(null);
  const [expanded, setExpanded] = useState(false);
  const [stage, setStage] = useState<Stage>("ask");
  const [shown, setShown] = useState<Shown | null>(null);
  useEffect(() => {
    api.approvalRequest(label).then(setRequest).catch(() => {});
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && api.denyApproval(label);
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [label]);
  // Only a query that changes nothing can run before it is allowed.
  const readsOnly = useMemo(() => {
    const statements = splitStatements(request?.sql ?? "");
    return statements.length > 0 && statements.every((s) => !isWrite(s.text));
  }, [request]);
  if (!request) return <div className="approve" />;
  const engine = request.engine === "MySQL" ? "mysql" : "postgres";
  const who = request.requester ?? "the command line";

  const showFirst = () => {
    setStage("show");
    api
      .showApprovalData(label, (s) => {
        if (s.stage === "running") return setStage("running");
        setShown(s);
        setStage("shown");
      })
      .catch(() => {});
  };

  return (
    <div className={`approve${expanded ? " expanded" : ""}${shown ? " shown" : ""}`} data-tauri-drag-region>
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
        Allow <b>{who}</b> {shown ? "to get this result from" : "to run a query on"} <b>{request.connection}</b>
      </p>
      <div className="approve-box">
        <div className="approve-place">
          <EngineBadge engine={engine} size={22} />
          <b className="ellipsis">{request.connection}</b>
          <span className="muted ellipsis">
            {[request.database, request.engine, request.environment].filter(Boolean).join(" · ")}
          </span>
        </div>
        <SqlView sql={request.sql} engine={engine} lines={shown ? 3 : 7} onOpen={setExpanded} />
      </div>
      {shown && <ShownData shown={shown} />}
      <div className="approve-foot">
        <button className="btn" onClick={() => api.denyApproval(label)}>
          Deny
        </button>
        <div className="grow" />
        {stage === "ask" && readsOnly && (
          <button className="btn" onClick={showFirst} title="Run the query and see its result here before sending it">
            Show Data First
          </button>
        )}
        <span>
          {stage === "ask" && (
            <>
              Authorize with <b>Touch ID</b>
            </>
          )}
          {stage === "show" && (
            <>
              Show the data with <b>Touch ID</b>
            </>
          )}
          {stage === "running" && "Running the query…"}
          {stage === "shown" && (
            <>
              Send to <b>{who}</b> with <b>Touch ID</b>
            </>
          )}
        </span>
        <span className="approve-touch">{stage === "running" && <span className="spinner" />}</span>
      </div>
    </div>
  );
}

/** What Show Data First returned: each result's rows, as the command gets them, or the error. */
function ShownData({ shown }: { shown: Shown }) {
  const [idx, setIdx] = useState(0);
  if (!shown.output) {
    return (
      <div className="approve-box approve-data failed">
        <div className="approve-error">{shown.error}</div>
      </div>
    );
  }
  const sets = shown.output.sets;
  const set = sets[Math.min(idx, sets.length - 1)];
  return (
    <div className="approve-box approve-data">
      <div className="approve-data-bar">
        {sets.length > 1 && (
          <div className="segmented small">
            {sets.map((_, i) => (
              <button key={i} className={i === idx ? "on" : ""} onClick={() => setIdx(i)}>
                Result {i + 1}
              </button>
            ))}
          </div>
        )}
        <span className="muted">
          {set ? rows(set) : "No result"} · {shown.output.elapsedMs} ms
        </span>
      </div>
      {set && set.columns.length > 0 ? <ReadOnlyGrid set={set} /> : <div className="empty">Nothing to show</div>}
    </div>
  );
}

function rows(set: ResultSet) {
  const plural = (n: number) => `${n.toLocaleString()} row${n === 1 ? "" : "s"}`;
  if (!set.columns.length) return `${plural(set.rowCount ?? 0)} affected`;
  if (!set.truncated) return plural(set.rows.length);
  const of = set.rowCount === null ? "" : ` of ${set.rowCount.toLocaleString()}`;
  return `The first ${set.rows.length.toLocaleString()}${of} rows`;
}

/** The results grid without sorting or editing. */
function ReadOnlyGrid({ set }: { set: ResultSet }) {
  const scroller = useRef<HTMLDivElement>(null);
  const widths = useMemo(() => columnWidths(set), [set]);
  const numeric = useMemo(() => set.columns.map((c) => NUMERIC_TYPE.test(c.typeName ?? "")), [set]);
  const template = `48px ${widths.map((w) => `${w}px`).join(" ")}`;
  const total = 48 + widths.reduce((a, b) => a + b, 0);
  const virtual = useVirtualizer({
    count: set.rows.length,
    getScrollElement: () => scroller.current,
    estimateSize: () => ROW_H,
    overscan: 12,
  });
  return (
    <div className="grid-scroll" ref={scroller}>
      <div style={{ width: total, minWidth: "100%" }}>
        <div className="grid-head" style={{ gridTemplateColumns: template }}>
          <div />
          {set.columns.map((c, i) => (
            <div key={i} className={`grid-hcell ${numeric[i] ? "num" : ""}`}>
              <span className="grid-hname">
                <span className="strong ellipsis">{c.name}</span>
              </span>
              <span className="mono type ellipsis">{c.typeName ?? ""}</span>
            </div>
          ))}
        </div>
        <div style={{ height: virtual.getTotalSize(), position: "relative" }}>
          {virtual.getVirtualItems().map((vr) => (
            <div
              key={vr.key}
              className={`grid-row ${vr.index % 2 ? "alt" : ""}`}
              style={{ gridTemplateColumns: template, transform: `translateY(${vr.start}px)` }}
            >
              <div className="grid-num">{vr.index + 1}</div>
              {set.rows[vr.index].map((v, ci) => (
                <div key={ci} className={`grid-cell ${numeric[ci] ? "num" : ""}`} title={v ?? "NULL"}>
                  {v === null ? <span className="null-pill">NULL</span> : v}
                </div>
              ))}
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
