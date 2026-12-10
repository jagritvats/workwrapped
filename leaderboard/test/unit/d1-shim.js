// Minimal in-memory D1 stand-in over node:sqlite, enough to drive the Worker's fetch handler
// in unit tests (prepare/bind/first/all/run/batch). Applies the real migrations.

import { DatabaseSync } from "node:sqlite";
import { readFileSync, readdirSync } from "node:fs";

const MIGRATIONS = new URL("../../migrations/", import.meta.url);

class Stmt {
  constructor(db, sql, args = []) {
    this.db = db;
    this.sql = sql;
    this.args = args;
  }
  bind(...args) {
    return new Stmt(this.db, this.sql, args.map((a) => (a instanceof Uint8Array ? a : a === undefined ? null : a)));
  }
  _exec() {
    const st = this.db.prepare(this.sql);
    if (/^\s*(select|with)\b/i.test(this.sql) || /\breturning\b/i.test(this.sql)) {
      const results = st.all(...this.args).map((r) => ({ ...r }));
      return { results, meta: { changes: results.length } };
    }
    const r = st.run(...this.args);
    return { results: [], meta: { changes: Number(r.changes) } };
  }
  async first(col) {
    const row = this._exec().results[0] ?? null;
    return row && col ? row[col] : row;
  }
  async all() {
    return { ...this._exec(), success: true };
  }
  async run() {
    return { ...this._exec(), success: true };
  }
}

export function makeD1() {
  const db = new DatabaseSync(":memory:");
  db.exec("PRAGMA foreign_keys = ON");
  for (const f of readdirSync(MIGRATIONS).filter((f) => f.endsWith(".sql")).sort())
    db.exec(readFileSync(new URL(f, MIGRATIONS), "utf8"));
  return {
    raw: db,
    prepare: (sql) => new Stmt(db, sql),
    async batch(stmts) {
      db.exec("BEGIN");
      try {
        const out = stmts.map((s) => ({ ...s._exec(), success: true }));
        db.exec("COMMIT");
        return out;
      } catch (e) {
        db.exec("ROLLBACK");
        throw e;
      }
    },
  };
}
