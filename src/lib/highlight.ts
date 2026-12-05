import { MySQL, PostgreSQL } from "@codemirror/lang-sql";
import { highlightCode, tagHighlighter, tags as t } from "@lezer/highlight";
import type { Engine } from "../types";

/** SQL colors, as classes styled in app.css (`.syn-*`): used by the editor and by read-only SQL. */
export const sqlHighlighter = tagHighlighter([
  { tag: t.keyword, class: "syn-keyword" },
  { tag: [t.typeName, t.standard(t.name)], class: "syn-function" },
  { tag: [t.string, t.special(t.string)], class: "syn-string" },
  { tag: [t.number, t.bool, t.null], class: "syn-number" },
  { tag: [t.lineComment, t.blockComment, t.comment], class: "syn-comment" },
  { tag: t.special(t.name), class: "syn-param" },
]);

const parse = (sql: string, engine: Engine) => (engine === "mysql" ? MySQL : PostgreSQL).language.parser.parse(sql);

/** Lines of highlighted SQL, each a list of [text, class] pieces ("" for plain text). */
export function highlightSql(sql: string, engine: Engine): [string, string][][] {
  const lines: [string, string][][] = [[]];
  const put = (text: string, cls: string) => lines[lines.length - 1].push([text, cls]);
  highlightCode(sql, parse(sql, engine), sqlHighlighter, put, () => lines.push([]));
  return lines;
}

/** Keywords that start a clause. */
const CLAUSES = new Set(
  "select from where group order having limit offset union intersect except join left right inner full cross values set returning".split(" "),
);
/** Keywords that a clause keyword continues: "left join", "delete from", "do update set". */
const JOINED = new Set("left right inner full cross outer natural delete update".split(" "));

/** SQL on one line, as programs send it, laid out to read: each statement, and each clause outside
 * parentheses, on its own line. Only spaces change. SQL that already has lines stays as written. */
export function readableSql(sql: string, engine: Engine): string {
  sql = sql.trim();
  if (sql.includes("\n")) return sql;
  const breaks: number[] = [];
  for (let statement = parse(sql, engine).topNode.firstChild; statement; statement = statement.nextSibling) {
    if (statement.from > 0) breaks.push(statement.from);
    let previous = "";
    for (let node = statement.firstChild; node; node = node.nextSibling) {
      const word = node.name === "Keyword" ? sql.slice(node.from, node.to).toLowerCase() : "";
      if (previous && CLAUSES.has(word) && !JOINED.has(previous)) breaks.push(node.from);
      previous = word || node.name;
    }
  }
  let out = "";
  let at = 0;
  for (const b of breaks) {
    out += sql.slice(at, b).trimEnd() + "\n";
    at = b;
  }
  return out + sql.slice(at);
}
