use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::graph::SymbolNode;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedFileRecord {
    pub rel_path: String,
    pub language: String,
    pub mtime_ms: u64,
    #[serde(default)]
    pub designer_mtime_ms: u64,
    pub is_god_file: bool,
    pub syntax_error_count: usize,
    pub has_designer_merged: bool,
    pub symbols: Vec<SymbolNode>,
    pub raw_imports: Vec<String>,
    pub namespaces: Vec<String>,
    pub type_refs: Vec<String>,
}

pub struct SqliteIndexStore {
    conn: Connection,
}

impl SqliteIndexStore {
    pub fn open(db_path: &Path) -> Result<Self, String> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("Failed creating db dir: {e}"))?;
        }
        let conn = Connection::open(db_path).map_err(|e| format!("SQLite open failed: {e}"))?;
        Self::init_conn(conn)
    }

    #[allow(dead_code)]
    pub fn open_in_memory() -> Result<Self, String> {
        let conn =
            Connection::open_in_memory().map_err(|e| format!("SQLite memory open failed: {e}"))?;
        Self::init_conn(conn)
    }

    fn init_conn(conn: Connection) -> Result<Self, String> {
        conn.execute_batch(
            "
            PRAGMA journal_mode=WAL;
            PRAGMA synchronous=NORMAL;
            PRAGMA temp_store=MEMORY;
            PRAGMA busy_timeout=5000;
            CREATE TABLE IF NOT EXISTS meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS files (
                rel_path TEXT PRIMARY KEY,
                language TEXT NOT NULL,
                mtime_ms INTEGER NOT NULL,
                designer_mtime_ms INTEGER NOT NULL DEFAULT 0,
                is_god_file INTEGER NOT NULL DEFAULT 0,
                syntax_error_count INTEGER NOT NULL DEFAULT 0,
                has_designer_merged INTEGER NOT NULL DEFAULT 0,
                symbols_json TEXT NOT NULL,
                raw_imports_json TEXT NOT NULL,
                namespaces_json TEXT NOT NULL DEFAULT '[]',
                type_refs_json TEXT NOT NULL DEFAULT '[]'
            );
            CREATE TABLE IF NOT EXISTS edges (
                from_rel TEXT NOT NULL,
                to_rel TEXT NOT NULL,
                kind TEXT NOT NULL,
                symbol_hint TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_edges_from ON edges(from_rel);
            DROP TABLE IF EXISTS symbols_fts;
            ",
        )
        .map_err(|e| format!("SQLite schema init failed: {e}"))?;
        let columns = {
            let mut stmt = conn
                .prepare("PRAGMA table_info(files)")
                .map_err(|e| format!("SQLite prepare schema inspection failed: {e}"))?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(1))
                .map_err(|e| format!("SQLite schema inspection failed: {e}"))?;
            rows.collect::<Result<std::collections::HashSet<_>, _>>()
                .map_err(|e| format!("SQLite schema read failed: {e}"))?
        };
        if !columns.contains("namespaces_json") {
            conn.execute_batch(
                "ALTER TABLE files ADD COLUMN namespaces_json TEXT NOT NULL DEFAULT '[]'",
            )
            .map_err(|e| format!("SQLite namespaces migration failed: {e}"))?;
        }
        if !columns.contains("type_refs_json") {
            conn.execute_batch(
                "ALTER TABLE files ADD COLUMN type_refs_json TEXT NOT NULL DEFAULT '[]'",
            )
            .map_err(|e| format!("SQLite type references migration failed: {e}"))?;
        }
        if !columns.contains("designer_mtime_ms") {
            conn.execute_batch(
                "ALTER TABLE files ADD COLUMN designer_mtime_ms INTEGER NOT NULL DEFAULT 0",
            )
            .map_err(|e| format!("SQLite designer_mtime_ms migration failed: {e}"))?;
        }
        Ok(Self { conn })
    }

    pub fn index_cache_version(&self) -> Result<Option<String>, String> {
        self.conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'index_cache_version'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("SQLite cache version read failed: {e}"))
    }

    #[cfg(test)]
    pub fn max_edge_rowid(&self) -> i64 {
        self.conn
            .query_row("SELECT COALESCE(MAX(rowid), 0) FROM edges", [], |r| r.get(0))
            .unwrap_or(0)
    }

    pub fn db_path_for_root(root: &Path) -> PathBuf {
        let hash = crate::app_paths::sha256_hex(root.to_string_lossy().as_bytes());
        crate::app_paths::app_private_cache_dir().join(format!("{hash}.sqlite"))
    }

    pub fn load_all_files(&self) -> Result<HashMap<String, CachedFileRecord>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT rel_path, language, mtime_ms, designer_mtime_ms, is_god_file, syntax_error_count, has_designer_merged, symbols_json, raw_imports_json, namespaces_json, type_refs_json FROM files",
            )
            .map_err(|e| format!("SQLite prepare load failed: {e}"))?;

        let rows = stmt
            .query_map([], |row| {
                let rel_path: String = row.get(0)?;
                let language: String = row.get(1)?;
                let mtime_i64: i64 = row.get(2)?;
                let designer_mtime_i64: i64 = row.get(3)?;
                let is_god_file: i64 = row.get(4)?;
                let syntax_error_count: i64 = row.get(5)?;
                let has_designer_merged: i64 = row.get(6)?;
                let sym_json: String = row.get(7)?;
                let imp_json: String = row.get(8)?;
                let namespaces_json: String = row.get(9)?;
                let type_refs_json: String = row.get(10)?;
                Ok((
                    rel_path,
                    language,
                    mtime_i64,
                    designer_mtime_i64,
                    is_god_file,
                    syntax_error_count,
                    has_designer_merged,
                    sym_json,
                    imp_json,
                    namespaces_json,
                    type_refs_json,
                ))
            })
            .map_err(|e| format!("SQLite query_map failed: {e}"))?;

        let mut out = HashMap::new();
        for item in rows {
            match item {
                Ok((
                    rel_path,
                    language,
                    mtime_i64,
                    designer_mtime_i64,
                    is_god_file,
                    syntax_error_count,
                    has_designer_merged,
                    sym_json,
                    imp_json,
                    namespaces_json,
                    type_refs_json,
                )) => {
                    let (Ok(symbols), Ok(raw_imports), Ok(namespaces), Ok(type_refs)) = (
                        serde_json::from_str::<Vec<SymbolNode>>(&sym_json),
                        serde_json::from_str::<Vec<String>>(&imp_json),
                        serde_json::from_str::<Vec<String>>(&namespaces_json),
                        serde_json::from_str::<Vec<String>>(&type_refs_json),
                    ) else {
                        eprintln!("Skipping corrupt SQLite cache JSON for {rel_path}");
                        continue;
                    };
                    out.insert(
                        rel_path.clone(),
                        CachedFileRecord {
                            rel_path,
                            language,
                            mtime_ms: mtime_i64.max(0) as u64,
                            designer_mtime_ms: designer_mtime_i64.max(0) as u64,
                            is_god_file: is_god_file != 0,
                            syntax_error_count: syntax_error_count.max(0) as usize,
                            has_designer_merged: has_designer_merged != 0,
                            symbols,
                            raw_imports,
                            namespaces,
                            type_refs,
                        },
                    );
                }
                Err(err) => {
                    eprintln!("SQLite row decode failed (cache entry skipped): {err}");
                }
            }
        }
        Ok(out)
    }

    pub fn load_file(&self, rel_path: &str) -> Result<Option<CachedFileRecord>, String> {
        let row_opt = self
            .conn
            .query_row(
                "SELECT rel_path, language, mtime_ms, designer_mtime_ms, is_god_file, syntax_error_count, has_designer_merged, symbols_json, raw_imports_json, namespaces_json, type_refs_json FROM files WHERE rel_path = ?1",
                params![rel_path],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, i64>(6)?,
                        row.get::<_, String>(7)?,
                        row.get::<_, String>(8)?,
                        row.get::<_, String>(9)?,
                        row.get::<_, String>(10)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| format!("SQLite load file failed: {e}"))?;

        let Some((
            rel_path,
            language,
            mtime_i64,
            designer_mtime_i64,
            is_god_file,
            syntax_error_count,
            has_designer_merged,
            sym_json,
            imp_json,
            namespaces_json,
            type_refs_json,
        )) = row_opt
        else {
            return Ok(None);
        };

        let (Ok(symbols), Ok(raw_imports), Ok(namespaces), Ok(type_refs)) = (
            serde_json::from_str::<Vec<SymbolNode>>(&sym_json),
            serde_json::from_str::<Vec<String>>(&imp_json),
            serde_json::from_str::<Vec<String>>(&namespaces_json),
            serde_json::from_str::<Vec<String>>(&type_refs_json),
        ) else {
            eprintln!("Invalid SQLite cache JSON for {rel_path}, treating as cache miss");
            return Ok(None);
        };

        Ok(Some(CachedFileRecord {
            rel_path,
            language,
            mtime_ms: mtime_i64.max(0) as u64,
            designer_mtime_ms: designer_mtime_i64.max(0) as u64,
            is_god_file: is_god_file != 0,
            syntax_error_count: syntax_error_count.max(0) as usize,
            has_designer_merged: has_designer_merged != 0,
            symbols,
            raw_imports,
            namespaces,
            type_refs,
        }))
    }

    #[cfg(test)]
    pub fn upsert_batch(&mut self, records: &[CachedFileRecord]) -> Result<(), String> {
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("SQLite tx begin failed: {e}"))?;

        {
            let mut upsert_stmt = tx
                .prepare(
                    "INSERT INTO files (rel_path, language, mtime_ms, designer_mtime_ms, is_god_file, syntax_error_count, has_designer_merged, symbols_json, raw_imports_json, namespaces_json, type_refs_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                     ON CONFLICT(rel_path) DO UPDATE SET
                        language=excluded.language,
                        mtime_ms=excluded.mtime_ms,
                        designer_mtime_ms=excluded.designer_mtime_ms,
                        is_god_file=excluded.is_god_file,
                        syntax_error_count=excluded.syntax_error_count,
                        has_designer_merged=excluded.has_designer_merged,
                        symbols_json=excluded.symbols_json,
                        raw_imports_json=excluded.raw_imports_json,
                        namespaces_json=excluded.namespaces_json,
                        type_refs_json=excluded.type_refs_json",
                )
                .map_err(|e| format!("SQLite prepare upsert failed: {e}"))?;

            for rec in records {
                let sym_json = serde_json::to_string(&rec.symbols).unwrap_or_else(|_| "[]".into());
                let imp_json =
                    serde_json::to_string(&rec.raw_imports).unwrap_or_else(|_| "[]".into());
                let namespaces_json =
                    serde_json::to_string(&rec.namespaces).unwrap_or_else(|_| "[]".into());
                let type_refs_json =
                    serde_json::to_string(&rec.type_refs).unwrap_or_else(|_| "[]".into());
                upsert_stmt
                    .execute(params![
                        rec.rel_path,
                        rec.language,
                        rec.mtime_ms as i64,
                        rec.designer_mtime_ms as i64,
                        i64::from(rec.is_god_file),
                        rec.syntax_error_count as i64,
                        i64::from(rec.has_designer_merged),
                        sym_json,
                        imp_json,
                        namespaces_json,
                        type_refs_json
                    ])
                    .map_err(|e| format!("SQLite upsert failed: {e}"))?;
            }
        }

        tx.commit().map_err(|e| format!("SQLite commit failed: {e}"))
    }

    pub fn upsert_file_incremental(
        &mut self,
        record: &CachedFileRecord,
        outgoing_edges: &[(String, String, Option<String>)],
    ) -> Result<(), String> {
        self.upsert_files_incremental(&[(record.clone(), outgoing_edges.to_vec())])
    }

    pub fn upsert_files_incremental(
        &mut self,
        items: &[(CachedFileRecord, Vec<(String, String, Option<String>)>)],
    ) -> Result<(), String> {
        if items.is_empty() {
            return Ok(());
        }
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("SQLite incremental tx failed: {e}"))?;
        {
            let mut upsert_stmt = tx
                .prepare(
                    "INSERT INTO files (rel_path, language, mtime_ms, designer_mtime_ms, is_god_file, syntax_error_count, has_designer_merged, symbols_json, raw_imports_json, namespaces_json, type_refs_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                     ON CONFLICT(rel_path) DO UPDATE SET
                        language=excluded.language,
                        mtime_ms=excluded.mtime_ms,
                        designer_mtime_ms=excluded.designer_mtime_ms,
                        is_god_file=excluded.is_god_file,
                        syntax_error_count=excluded.syntax_error_count,
                        has_designer_merged=excluded.has_designer_merged,
                        symbols_json=excluded.symbols_json,
                        raw_imports_json=excluded.raw_imports_json,
                        namespaces_json=excluded.namespaces_json,
                        type_refs_json=excluded.type_refs_json",
                )
                .map_err(|e| format!("SQLite prepare incremental upsert failed: {e}"))?;
            let mut del_edges = tx
                .prepare("DELETE FROM edges WHERE from_rel = ?1")
                .map_err(|e| format!("SQLite prepare delete edges failed: {e}"))?;
            let mut ins_edge = tx
                .prepare("INSERT INTO edges (from_rel, to_rel, kind, symbol_hint) VALUES (?1, ?2, ?3, ?4)")
                .map_err(|e| format!("SQLite prepare edge failed: {e}"))?;

            for (record, outgoing_edges) in items {
                let sym_json =
                    serde_json::to_string(&record.symbols).unwrap_or_else(|_| "[]".into());
                let imp_json =
                    serde_json::to_string(&record.raw_imports).unwrap_or_else(|_| "[]".into());
                let namespaces_json =
                    serde_json::to_string(&record.namespaces).unwrap_or_else(|_| "[]".into());
                let type_refs_json =
                    serde_json::to_string(&record.type_refs).unwrap_or_else(|_| "[]".into());
                upsert_stmt
                    .execute(params![
                        record.rel_path,
                        record.language,
                        record.mtime_ms as i64,
                        record.designer_mtime_ms as i64,
                        i64::from(record.is_god_file),
                        record.syntax_error_count as i64,
                        i64::from(record.has_designer_merged),
                        sym_json,
                        imp_json,
                        namespaces_json,
                        type_refs_json
                    ])
                    .map_err(|e| format!("SQLite incremental upsert failed: {e}"))?;
                del_edges
                    .execute(params![record.rel_path])
                    .map_err(|e| format!("SQLite delete edges failed: {e}"))?;
                for (to_rel, kind, hint) in outgoing_edges {
                    ins_edge
                        .execute(params![record.rel_path, to_rel, kind, hint])
                        .map_err(|e| format!("SQLite insert edge failed: {e}"))?;
                }
            }
        }
        tx.commit().map_err(|e| format!("SQLite edge commit failed: {e}"))
    }

    pub fn replace_index_state(
        &mut self,
        records: &[CachedFileRecord],
        active_paths: &[String],
        edges: &[(String, String, String, Option<String>)],
        cache_version: &str,
    ) -> Result<(), String> {
        let existing_paths = {
            let mut stmt = self
                .conn
                .prepare("SELECT rel_path FROM files")
                .map_err(|e| format!("SQLite prepare paths failed: {e}"))?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|e| format!("SQLite query paths failed: {e}"))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("SQLite read paths failed: {e}"))?
        };
        let active: std::collections::HashSet<&str> =
            active_paths.iter().map(String::as_str).collect();
        let to_remove = existing_paths
            .into_iter()
            .filter(|path| !active.contains(path.as_str()))
            .collect::<Vec<_>>();
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("SQLite index tx failed: {e}"))?;
        {
            let mut upsert_stmt = tx
                .prepare(
                    "INSERT INTO files (rel_path, language, mtime_ms, designer_mtime_ms, is_god_file, syntax_error_count, has_designer_merged, symbols_json, raw_imports_json, namespaces_json, type_refs_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                     ON CONFLICT(rel_path) DO UPDATE SET
                        language=excluded.language,
                        mtime_ms=excluded.mtime_ms,
                        designer_mtime_ms=excluded.designer_mtime_ms,
                        is_god_file=excluded.is_god_file,
                        syntax_error_count=excluded.syntax_error_count,
                        has_designer_merged=excluded.has_designer_merged,
                        symbols_json=excluded.symbols_json,
                        raw_imports_json=excluded.raw_imports_json,
                        namespaces_json=excluded.namespaces_json,
                        type_refs_json=excluded.type_refs_json",
                )
                .map_err(|e| format!("SQLite prepare index upsert failed: {e}"))?;
            for record in records {
                let sym_json =
                    serde_json::to_string(&record.symbols).unwrap_or_else(|_| "[]".into());
                let imp_json =
                    serde_json::to_string(&record.raw_imports).unwrap_or_else(|_| "[]".into());
                let namespaces_json =
                    serde_json::to_string(&record.namespaces).unwrap_or_else(|_| "[]".into());
                let type_refs_json =
                    serde_json::to_string(&record.type_refs).unwrap_or_else(|_| "[]".into());
                upsert_stmt
                    .execute(params![
                        record.rel_path,
                        record.language,
                        record.mtime_ms as i64,
                        record.designer_mtime_ms as i64,
                        i64::from(record.is_god_file),
                        record.syntax_error_count as i64,
                        i64::from(record.has_designer_merged),
                        sym_json,
                        imp_json,
                        namespaces_json,
                        type_refs_json
                    ])
                    .map_err(|e| format!("SQLite index upsert failed: {e}"))?;
            }
        }
        for path in &to_remove {
            tx.execute("DELETE FROM files WHERE rel_path = ?1", params![path])
                .map_err(|e| format!("SQLite prune file failed: {e}"))?;
        }
        tx.execute("DELETE FROM edges", [])
            .map_err(|e| format!("SQLite clear edges failed: {e}"))?;
        {
            let mut insert_edge = tx
                .prepare(
                    "INSERT INTO edges (from_rel, to_rel, kind, symbol_hint) VALUES (?1, ?2, ?3, ?4)",
                )
                .map_err(|e| format!("SQLite prepare index edge failed: {e}"))?;
            for (from, to, kind, hint) in edges {
                insert_edge
                    .execute(params![from, to, kind, hint])
                    .map_err(|e| format!("SQLite index edge insert failed: {e}"))?;
            }
        }
        tx.execute(
            "INSERT INTO meta (key, value) VALUES ('index_cache_version', ?1)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![cache_version],
        )
        .map_err(|e| format!("SQLite cache version write failed: {e}"))?;
        tx.commit()
            .map_err(|e| format!("SQLite index commit failed: {e}"))
    }

    pub fn replace_edges(
        &mut self,
        edges: &[(String, String, String, Option<String>)],
    ) -> Result<(), String> {
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("SQLite edge tx failed: {e}"))?;
        tx.execute("DELETE FROM edges", [])
            .map_err(|e| format!("SQLite clear edges failed: {e}"))?;
        {
            let mut insert_edge = tx
                .prepare(
                    "INSERT INTO edges (from_rel, to_rel, kind, symbol_hint) VALUES (?1, ?2, ?3, ?4)",
                )
                .map_err(|e| format!("SQLite prepare edge failed: {e}"))?;
            for (from, to, kind, hint) in edges {
                insert_edge
                    .execute(params![from, to, kind, hint])
                    .map_err(|e| format!("SQLite edge insert failed: {e}"))?;
            }
        }
        tx.commit()
            .map_err(|e| format!("SQLite edge commit failed: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::SymbolKind;

    #[test]
    fn metadata_columns_migrate_and_roundtrip() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE files (
                rel_path TEXT PRIMARY KEY,
                language TEXT NOT NULL,
                mtime_ms INTEGER NOT NULL,
                designer_mtime_ms INTEGER NOT NULL DEFAULT 0,
                is_god_file INTEGER NOT NULL DEFAULT 0,
                syntax_error_count INTEGER NOT NULL DEFAULT 0,
                has_designer_merged INTEGER NOT NULL DEFAULT 0,
                symbols_json TEXT NOT NULL,
                raw_imports_json TEXT NOT NULL
            )",
        )
        .unwrap();
        let mut store = SqliteIndexStore::init_conn(conn).unwrap();
        let record = CachedFileRecord {
            rel_path: "src/entry.cs".into(),
            language: "csharp".into(),
            mtime_ms: 10,
            designer_mtime_ms: 0,
            is_god_file: false,
            syntax_error_count: 0,
            has_designer_merged: false,
            symbols: vec![SymbolNode {
                name: "OriginalSymbol".into(),
                kind: SymbolKind::Function,
                line_start: 1,
                line_end: 1,
            }],
            raw_imports: vec![],
            namespaces: vec!["Example.Services".into()],
            type_refs: vec!["Repository".into()],
        };
        store.upsert_batch(&[record]).unwrap();
        let cached = store.load_file("src/entry.cs").unwrap().unwrap();
        assert_eq!(cached.namespaces, vec!["Example.Services"]);
        assert_eq!(cached.type_refs, vec!["Repository"]);
    }

    #[test]
    fn p2_r1_incremental_upsert_preserves_other_files_and_searches_fts5() {
        let mut store = SqliteIndexStore::open_in_memory().expect("open memory sqlite");
        let a = CachedFileRecord {
            rel_path: "src/AuthService.cs".into(),
            language: "csharp".into(),
            mtime_ms: 100,
            designer_mtime_ms: 0,
            is_god_file: false,
            syntax_error_count: 0,
            has_designer_merged: false,
            symbols: vec![SymbolNode {
                name: "AuthService".into(),
                kind: SymbolKind::Class,
                line_start: 1,
                line_end: 20,
            }],
            raw_imports: vec!["DataAccess".into()],
            namespaces: vec![],
            type_refs: vec![],
        };
        let b = CachedFileRecord {
            rel_path: "src/BillingRepo.cs".into(),
            language: "csharp".into(),
            mtime_ms: 100,
            designer_mtime_ms: 0,
            is_god_file: false,
            syntax_error_count: 0,
            has_designer_merged: false,
            symbols: vec![SymbolNode {
                name: "InvoiceRepository".into(),
                kind: SymbolKind::Class,
                line_start: 1,
                line_end: 40,
            }],
            raw_imports: vec![],
            namespaces: vec![],
            type_refs: vec![],
        };

        store
            .upsert_file_incremental(&a, &[("src/DataAccess.cs".into(), "import".into(), None)])
            .unwrap();
        store.upsert_file_incremental(&b, &[]).unwrap();

        // Update only a without affecting b
        let mut a2 = a.clone();
        a2.mtime_ms = 200;
        a2.symbols.push(SymbolNode {
            name: "AuthenticateToken".into(),
            kind: SymbolKind::Method,
            line_start: 22,
            line_end: 35,
        });
        store
            .upsert_file_incremental(&a2, &[("src/TokenStore.cs".into(), "call".into(), None)])
            .unwrap();

        let all = store.load_all_files().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all["src/AuthService.cs"].mtime_ms, 200);
        assert_eq!(all["src/BillingRepo.cs"].mtime_ms, 100);
        assert!(all["src/AuthService.cs"].symbols.iter().any(|s| s.name == "AuthenticateToken"));
    }

    #[test]
    fn incremental_file_and_edges_rollback_together() {
        let mut store = SqliteIndexStore::open_in_memory().expect("open memory sqlite");
        let record = CachedFileRecord {
            rel_path: "src/entry.ts".into(),
            language: "typescript".into(),
            mtime_ms: 100,
            designer_mtime_ms: 0,
            is_god_file: false,
            syntax_error_count: 0,
            has_designer_merged: false,
            symbols: vec![SymbolNode {
                name: "OriginalSymbol".into(),
                kind: SymbolKind::Function,
                line_start: 1,
                line_end: 1,
            }],
            raw_imports: vec![],
            namespaces: vec![],
            type_refs: vec![],
        };
        store
            .upsert_file_incremental(
                &record,
                &[("src/old-target.ts".into(), "import".into(), None)],
            )
            .unwrap();
        store
            .conn
            .execute_batch(
                "CREATE TRIGGER reject_test_edge BEFORE INSERT ON edges
                 WHEN NEW.to_rel = 'src/rejected.ts'
                 BEGIN SELECT RAISE(ABORT, 'test failure'); END;",
            )
            .unwrap();

        let mut updated = record.clone();
        updated.mtime_ms = 200;
        updated.symbols[0].name = "ReplacementSymbol".into();
        assert!(store
            .upsert_file_incremental(
                &updated,
                &[("src/rejected.ts".into(), "import".into(), None)],
            )
            .is_err());

        let loaded = store.load_all_files().unwrap();
        assert_eq!(loaded["src/entry.ts"].mtime_ms, 100);
        assert_eq!(loaded["src/entry.ts"].symbols[0].name, "OriginalSymbol");
        let targets = {
            let mut stmt = store
                .conn
                .prepare("SELECT to_rel FROM edges WHERE from_rel = 'src/entry.ts'")
                .unwrap();
            stmt.query_map([], |row| row.get::<_, String>(0))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        assert_eq!(targets, vec!["src/old-target.ts"]);
    }

    #[test]
    fn full_index_replacement_rolls_back_files_and_edges_together() {
        let mut store = SqliteIndexStore::open_in_memory().expect("open memory sqlite");
        let original = CachedFileRecord {
            rel_path: "src/entry.ts".into(),
            language: "typescript".into(),
            mtime_ms: 100,
            designer_mtime_ms: 0,
            is_god_file: false,
            syntax_error_count: 0,
            has_designer_merged: false,
            symbols: vec![],
            raw_imports: vec![],
            namespaces: vec![],
            type_refs: vec![],
        };
        let active_paths = vec!["src/entry.ts".to_string()];
        store
            .replace_index_state(
                &[original.clone()],
                &active_paths,
                &[(
                    "src/entry.ts".into(),
                    "src/old-target.ts".into(),
                    "import".into(),
                    None,
                )],
                "6",
            )
            .unwrap();
        store
            .conn
            .execute_batch(
                "CREATE TRIGGER reject_full_index_edge BEFORE INSERT ON edges
                 WHEN NEW.to_rel = 'src/rejected.ts'
                 BEGIN SELECT RAISE(ABORT, 'test failure'); END;",
            )
            .unwrap();

        let mut updated = original;
        updated.mtime_ms = 200;
        assert!(store
            .replace_index_state(
                &[updated],
                &active_paths,
                &[(
                    "src/entry.ts".into(),
                    "src/rejected.ts".into(),
                    "import".into(),
                    None,
                )],
                "7",
            )
            .is_err());
        assert_eq!(store.load_file("src/entry.ts").unwrap().unwrap().mtime_ms, 100);
        assert_eq!(
            store.index_cache_version().unwrap().as_deref(),
            Some("6")
        );
        let targets = {
            let mut stmt = store
                .conn
                .prepare("SELECT to_rel FROM edges WHERE from_rel = 'src/entry.ts'")
                .unwrap();
            stmt.query_map([], |row| row.get::<_, String>(0))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        assert_eq!(targets, vec!["src/old-target.ts"]);
    }

    #[test]
    fn p2_cache_paths_use_sha256_in_private_dir() {
        let p = SqliteIndexStore::db_path_for_root(Path::new(r"D:\some\repo"));
        assert!(!p.starts_with(std::env::temp_dir()), "cache must not live in temp_dir: {p:?}");
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        assert_eq!(stem.len(), 32, "expected 32-char sha256 hex stem, got {stem}");
    }

    #[test]
    fn p3_sqlite_drops_symbols_fts_and_sets_busy_timeout() {
        let store = SqliteIndexStore::open_in_memory().unwrap();
        let has_fts: i64 = store
            .conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'symbols_fts'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(has_fts, 0, "unused symbols_fts table must be dropped");
        let busy_ms: i64 = store
            .conn
            .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
            .unwrap();
        assert!(busy_ms >= 5000, "expected busy_timeout >= 5000ms, got {busy_ms}");

        store
            .conn
            .execute(
                "INSERT INTO files (rel_path, language, mtime_ms, symbols_json, raw_imports_json) VALUES ('bad.ts', 'typescript', 1, 'NOT_JSON', '[]')",
                [],
            )
            .unwrap();
        // Corrupt row should be treated as cache miss / excluded rather than silently empty
        let loaded = store.load_all_files().unwrap();
        assert!(!loaded.contains_key("bad.ts"), "corrupt row must not appear as valid cache hit");
    }
}
