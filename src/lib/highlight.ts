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

/** Characters that change how the text around them shows without showing themselves: direction
 * marks and overrides, zero-width spaces. Split out so they can be shown by their code. */
const HIDDEN = /([\u061c\u200b-\u200f\u202a-\u202e\u2060-\u2064\u2066-\u2069\ufeff])/;
const code = (c: string) => `<U+${c.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}>`;

/** Lines of highlighted SQL, each a list of [text, class] pieces ("" for plain text). Invisible
 * characters show as their code (`syn-hidden`), so the SQL can't look unlike what runs. Past
 * `colored` characters the text stays plain, so a very long query still shows at once. */
export function highlightSql(sql: string, engine: Engine, colored = 20_000): [string, string][][] {
  const lines: [string, string][][] = [[]];
  const put = (text: string, cls: string) =>
    text.split(HIDDEN).forEach((part, i) => {
      if (part) lines[lines.length - 1].push(i % 2 ? [code(part), "syn-hidden"] : [part, cls]);
    });
  // Not between the two halves of a character.
  const cut = /[\ud800-\udbff]/.test(sql[colored - 1] ?? "") ? colored - 1 : colored;
  const head = sql.slice(0, cut);
  highlightCode(head, parse(head, engine), sqlHighlighter, put, () => lines.push([]));
  sql.slice(cut).split("\n").forEach((text, i) => {
    if (i) lines.push([]);
    put(text, "");
  });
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
