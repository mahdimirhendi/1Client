import { useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { highlightSql, readableSql } from "../lib/highlight";
import type { Engine } from "../types";

/** Read-only SQL, laid out and colored like the editor. Taller than `lines`, it shows that many
 * and a button for the rest; `onOpen` hears when it opens or closes. */
export function SqlView({
  sql,
  engine,
  lines = 7,
  onOpen,
}: {
  sql: string;
  engine: Engine;
  lines?: number;
  onOpen?: (open: boolean) => void;
}) {
  const [open, setOpen] = useState(false);
  const [long, setLong] = useState(false);
  const pre = useRef<HTMLPreElement>(null);
  const all = useMemo(() => highlightSql(readableSql(sql, engine), engine), [sql, engine]);
  useLayoutEffect(() => {
    const el = pre.current;
    if (el && !open) setLong(el.scrollHeight > el.clientHeight + 1);
  }, [all, open]);
  const toggle = () => {
    setOpen(!open);
    onOpen?.(!open);
  };
  return (
    <div className={`sql-view${open ? " open" : long ? " folded" : ""}`} style={{ "--sql-lines": lines } as CSSProperties}>
      <pre ref={pre} className="mono">
        {all.map((line, i) => (
          <div key={i}>
            {line.length ? line.map(([text, cls], j) => (cls ? <span key={j} className={cls}>{text}</span> : text)) : " "}
          </div>
        ))}
      </pre>
      {long && (
        <button className="link-btn sql-view-more" onClick={toggle}>
          {open ? "Show less" : "Show the whole query"}
        </button>
      )}
    </div>
  );
}
