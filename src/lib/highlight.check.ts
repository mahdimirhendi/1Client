// Quick check of read-only SQL (the approval panel's query): npm run check:highlight
import assert from "node:assert/strict";
import { highlightSql, readableSql } from "./highlight.ts";

const lines = (sql: string, engine: "postgres" | "mysql" = "postgres") => readableSql(sql, engine).split("\n");

// One line from a program: each clause on its own line; strings and subqueries stay whole.
assert.deepEqual(
  lines("select a, count(b) from t left outer join u on u.id = t.u where s = 'from where' and x in (select 1 from v) order by a desc limit 5"),
  ["select a, count(b)", "from t", "left outer join u on u.id = t.u", "where s = 'from where' and x in (select 1 from v)", "order by a desc", "limit 5"],
);
assert.deepEqual(lines("update t set a = 1 where id = 2 returning *"), ["update t", "set a = 1", "where id = 2", "returning *"]);
assert.deepEqual(lines("delete from t where id = 1"), ["delete from t", "where id = 1"]);
assert.deepEqual(lines("insert into t (a) values (1); select 2", "mysql"), ["insert into t (a)", "values (1);", "select 2"]);
assert.deepEqual(lines("insert into t values (1) on conflict (id) do update set a = 2"), ["insert into t", "values (1) on conflict (id) do update set a = 2"]);

// Only spaces change: the words and their case stay as sent.
const sent = "SELECT  Name FROM Users WHERE note = 'a  b' -- see JOIN later";
assert.equal(readableSql(sent, "postgres").replace(/\s+/g, " "), sent.replace(/\s+/g, " "));

// SQL that already has lines is shown as written.
assert.equal(readableSql("select 1\n  from t  ", "postgres"), "select 1\n  from t");

// Colors: keywords, strings and numbers get the editor's classes; lines follow the text.
const colored = highlightSql("select 'x', 1\nfrom t", "postgres");
assert.equal(colored.length, 2);
assert.deepEqual(colored[0].filter(([, cls]) => cls), [["select", "syn-keyword"], ["'x'", "syn-string"], ["1", "syn-number"]]);
assert.equal(colored.flat().map(([text]) => text).join(""), "select 'x', 1from t");

// Invisible characters that could disguise the query show by their code.
const disguised = highlightSql("select 1 -- \u202e;2 tceles\n", "postgres");
assert.deepEqual(disguised[0].find(([, cls]) => cls === "syn-hidden"), ["<U+202E>", "syn-hidden"]);
assert.ok(!disguised.flat().some(([text]) => text.includes("\u202e")));

// A very long query shows whole, colored only at the start.
const long = highlightSql(`select 1;\n${"select 'x';\n".repeat(3000)}`, "postgres", 100);
assert.equal(long.length, 3002);
assert.equal(long.flat().map(([text]) => text).join("").length, 9 + 11 * 3000);
assert.deepEqual(long.at(-2), [["select 'x';", ""]]);

console.log("highlight checks passed");
