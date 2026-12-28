//! Persistência SQLite e ciclo de vida dos arquivos PNG (RFC §06, Apêndice A).

use crate::config::HistoryConfig;
use crate::hash::content_hash;
use crate::types::{ClipboardPayload, ContentType, Item, ItemId, ItemSummary};
use rusqlite::{
    params, Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior,
};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MIGRATION: &str = include_str!("../../../docs/migration.sql");

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("banco corrompido ou ilegível: {0}")]
    Corrupt(String),
    #[error("erro SQLite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("erro de E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("PNG inválido: {0}")]
    InvalidPng(String),
    #[error("limite excedido: {0}")]
    LimitExceeded(String),
    #[error("versão de migração não suportada: {0}")]
    UnsupportedVersion(i64),
}

pub struct Repository {
    conn: Connection,
    data_dir: PathBuf,
    tmp_seq: AtomicU64,
}

impl Repository {
    pub fn open(data_dir: &Path) -> Result<Self, StorageError> {
        fs::create_dir_all(data_dir)?;
        restrict_dir(data_dir)?;
        let images = data_dir.join("images");
        fs::create_dir_all(&images)?;
        restrict_dir(&images)?;

        let db_path = data_dir.join("history.db");
        let conn = Connection::open_with_flags(
            &db_path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        )
        .map_err(|e| StorageError::Corrupt(e.to_string()))?;
        restrict_file(&db_path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;

        match conn.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0)) {
            Ok(result) if result == "ok" => {}
            Ok(result) => return Err(StorageError::Corrupt(result)),
            Err(e) => return Err(StorageError::Corrupt(e.to_string())),
        }

        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        match version {
            0 => conn.execute_batch(MIGRATION)?,
            1 => {}
            other => return Err(StorageError::UnsupportedVersion(other)),
        }
        restrict_file(&db_path)?;

        let repo = Self {
            conn,
            data_dir: data_dir.to_path_buf(),
            tmp_seq: AtomicU64::new(0),
        };
        repo.process_pending_delete()?;
        repo.reconcile_files()?;
        Ok(repo)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn user_version(&self) -> Result<i64, StorageError> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    pub fn integrity_check(&self) -> Result<(), StorageError> {
        let result: String = self
            .conn
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
        if result == "ok" {
            Ok(())
        } else {
            Err(StorageError::Corrupt(result))
        }
    }

    pub fn next_use_seq(&self) -> Result<i64, StorageError> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(MAX(use_seq), 0) + 1 FROM clipboard_items",
            [],
            |row| row.get(0),
        )?)
    }

    fn next_use_seq_tx(tx: &Transaction<'_>) -> Result<i64, StorageError> {
        Ok(tx.query_row(
            "SELECT COALESCE(MAX(use_seq), 0) + 1 FROM clipboard_items",
            [],
            |row| row.get(0),
        )?)
    }

    pub fn insert_or_touch(
        &mut self,
        payload: &ClipboardPayload,
        limits: &HistoryConfig,
        now_ms: i64,
    ) -> Result<Item, StorageError> {
        validate_payload(payload, limits)?;
        let hash = content_hash(payload.content_type(), payload.bytes());
        let image_rel = match payload {
            ClipboardPayload::Text(_) => None,
            ClipboardPayload::Image { bytes, .. } => {
                self.write_png_atomic(&hash, bytes)?;
                Some(format!("images/{hash}.png"))
            }
        };

        let outcome = (|| -> Result<Item, StorageError> {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            if let Some(rel) = &image_rel {
                tx.execute(
                    "DELETE FROM pending_delete WHERE image_path = ?1",
                    params![rel],
                )?;
            }
            let seq = Self::next_use_seq_tx(&tx)?;
            let text_content = match payload {
                ClipboardPayload::Text(t) => Some(t.as_str()),
                ClipboardPayload::Image { .. } => None,
            };
            let existing: Option<ItemId> = tx
                .query_row(
                    "SELECT id FROM clipboard_items WHERE content_hash = ?1",
                    params![hash],
                    |row| row.get(0),
                )
                .optional()?;

            let id = match existing {
                Some(id) => {
                    tx.execute(
                        "UPDATE clipboard_items SET last_used_at = ?1, use_seq = ?2 WHERE id = ?3",
                        params![now_ms, seq, id],
                    )?;
                    id
                }
                None => {
                    tx.execute(
                        "INSERT INTO clipboard_items
                         (content_type, text_content, image_path, content_hash, is_pinned,
                          created_at, last_used_at, use_seq)
                         VALUES (?1, ?2, ?3, ?4, 0, ?5, ?5, ?6)",
                        params![
                            payload.content_type().as_str(),
                            text_content,
                            image_rel,
                            hash,
                            now_ms,
                            seq,
                        ],
                    )?;
                    tx.last_insert_rowid()
                }
            };
            apply_quota(&tx, limits)?;
            tx.commit()?;
            self.get(id)?
                .ok_or_else(|| StorageError::Corrupt("item inserido ausente".into()))
        })();

        if outcome.is_err() {
            if let Some(rel) = &image_rel {
                self.remove_if_unreferenced(rel);
            }
            return outcome;
        }
        self.process_pending_delete()?;
        self.reconcile_files()?;
        outcome
    }

    pub fn get(&self, id: ItemId) -> Result<Option<Item>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, content_type, text_content, image_path, content_hash, is_pinned,
                    created_at, last_used_at, use_seq
             FROM clipboard_items WHERE id = ?1",
        )?;
        let row = stmt
            .query_row(params![id], |row| {
                Ok(Item {
                    id: row.get(0)?,
                    content_type: parse_content_type(row.get(1)?),
                    text_content: row.get(2)?,
                    image_path: row.get(3)?,
                    content_hash: row.get(4)?,
                    is_pinned: row.get::<_, i64>(5)? != 0,
                    created_at: row.get(6)?,
                    last_used_at: row.get(7)?,
                    use_seq: row.get(8)?,
                    available: true,
                })
            })
            .optional()?;
        Ok(row.map(|mut item| {
            item.available = match &item.image_path {
                Some(rel) => self.is_regular_file(&self.data_dir.join(rel)),
                None => true,
            };
            item
        }))
    }

    pub fn list(&self) -> Result<Vec<ItemSummary>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, content_type, text_content, image_path, content_hash, is_pinned,
                    created_at, last_used_at, use_seq
             FROM clipboard_items ORDER BY is_pinned DESC, use_seq DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Item {
                id: row.get(0)?,
                content_type: parse_content_type(row.get(1)?),
                text_content: row.get(2)?,
                image_path: row.get(3)?,
                content_hash: row.get(4)?,
                is_pinned: row.get::<_, i64>(5)? != 0,
                created_at: row.get(6)?,
                last_used_at: row.get(7)?,
                use_seq: row.get(8)?,
                available: true,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            let item = row?;
            let available = match &item.image_path {
                Some(rel) => self.is_regular_file(&self.data_dir.join(rel)),
                None => true,
            };
            let (preview, width, height) = match &item.content_type {
                ContentType::Text => (
                    preview_text(item.text_content.as_deref().unwrap_or("")),
                    None,
                    None,
                ),
                ContentType::Image => {
                    let path = item.image_path.as_deref().map(|p| self.data_dir.join(p));
                    // Só o cabeçalho é lido: um PNG de 10 MiB não precisa ser
                    // carregado inteiro para revelar suas dimensões.
                    let dims = path
                        .as_deref()
                        .and_then(png_header)
                        .and_then(|bytes| png_dimensions(&bytes).ok());
                    let preview = match dims {
                        Some((w, h)) => format!("Imagem PNG · {w} × {h}"),
                        None => "Imagem PNG indisponível".to_string(),
                    };
                    (preview, dims.map(|d| d.0), dims.map(|d| d.1))
                }
            };
            out.push(ItemSummary {
                id: item.id,
                content_type: item.content_type,
                preview,
                image_path: match item.content_type {
                    ContentType::Image => item.image_path.clone(),
                    ContentType::Text => None,
                },
                width,
                height,
                is_pinned: item.is_pinned,
                created_at: item.created_at,
                last_used_at: item.last_used_at,
                use_seq: item.use_seq,
                available,
            });
        }
        Ok(out)
    }

    pub fn set_pinned(
        &mut self,
        id: ItemId,
        pinned: bool,
        limits: &HistoryConfig,
        now_ms: i64,
    ) -> Result<Option<Item>, StorageError> {
        let outcome = (|| -> Result<Option<Item>, StorageError> {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            let exists: Option<i64> = tx
                .query_row(
                    "SELECT is_pinned FROM clipboard_items WHERE id = ?1",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?;
            if exists.is_none() {
                return Ok(None);
            }
            if pinned {
                tx.execute(
                    "UPDATE clipboard_items SET is_pinned = 1 WHERE id = ?1",
                    params![id],
                )?;
            } else {
                let seq = Self::next_use_seq_tx(&tx)?;
                tx.execute(
                    "UPDATE clipboard_items SET is_pinned = 0, use_seq = ?1, last_used_at = ?2 WHERE id = ?3",
                    params![seq, now_ms, id],
                )?;
            }
            apply_quota(&tx, limits)?;
            tx.commit()?;
            self.get(id)
        })();
        self.process_pending_delete()?;
        self.reconcile_files()?;
        outcome
    }

    pub fn touch(&mut self, id: ItemId, now_ms: i64) -> Result<Option<Item>, StorageError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let seq = Self::next_use_seq_tx(&tx)?;
        let changed = tx.execute(
            "UPDATE clipboard_items SET use_seq = ?1, last_used_at = ?2 WHERE id = ?3",
            params![seq, now_ms, id],
        )?;
        tx.commit()?;
        if changed == 0 {
            return Ok(None);
        }
        self.get(id)
    }

    pub fn delete(&mut self, id: ItemId) -> Result<bool, StorageError> {
        let outcome = (|| -> Result<bool, StorageError> {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            let existing: Option<Option<String>> = tx
                .query_row(
                    "SELECT image_path FROM clipboard_items WHERE id = ?1",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(image_path) = existing else {
                return Ok(false);
            };
            tx.execute("DELETE FROM clipboard_items WHERE id = ?1", params![id])?;
            if let Some(rel) = image_path {
                tx.execute(
                    "INSERT OR IGNORE INTO pending_delete (image_path) VALUES (?1)",
                    params![rel],
                )?;
            }
            tx.commit()?;
            Ok(true)
        })();
        self.process_pending_delete()?;
        self.reconcile_files()?;
        outcome
    }

    pub fn clear_recent(&mut self) -> Result<(), StorageError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        queue_deletions(
            &tx,
            "SELECT image_path FROM clipboard_items WHERE is_pinned = 0 AND image_path IS NOT NULL",
        )?;
        tx.execute("DELETE FROM clipboard_items WHERE is_pinned = 0", [])?;
        tx.commit()?;
        self.process_pending_delete()?;
        self.reconcile_files()?;
        Ok(())
    }

    pub fn clear_all(&mut self) -> Result<(), StorageError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        queue_deletions(
            &tx,
            "SELECT image_path FROM clipboard_items WHERE image_path IS NOT NULL",
        )?;
        tx.execute("DELETE FROM clipboard_items", [])?;
        tx.commit()?;
        self.process_pending_delete()?;
        self.reconcile_files()?;
        Ok(())
    }

    pub fn recover_pending_deletes(&mut self) -> Result<(), StorageError> {
        self.process_pending_delete()?;
        self.reconcile_files()
    }

    pub fn reconcile_files(&self) -> Result<(), StorageError> {
        let images = self.data_dir.join("images");
        for entry in fs::read_dir(&images)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if file_type.is_symlink() {
                fs::remove_file(entry.path())?;
                continue;
            }
            if !file_type.is_file() || !is_generated_name(&name) {
                continue;
            }
            let rel = format!("images/{name}");
            if self.is_referenced(&rel)? {
                continue;
            }
            fs::remove_file(entry.path())?;
        }
        Ok(())
    }

    pub fn counts(&self) -> Result<(usize, usize), StorageError> {
        let pinned: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM clipboard_items WHERE is_pinned = 1",
            [],
            |r| r.get(0),
        )?;
        let recent: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM clipboard_items WHERE is_pinned = 0",
            [],
            |r| r.get(0),
        )?;
        Ok((pinned as usize, recent as usize))
    }

    fn is_referenced(&self, rel: &str) -> Result<bool, StorageError> {
        let in_items: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM clipboard_items WHERE image_path = ?1",
            params![rel],
            |r| r.get(0),
        )?;
        let in_pending: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM pending_delete WHERE image_path = ?1",
            params![rel],
            |r| r.get(0),
        )?;
        Ok(in_items + in_pending > 0)
    }

    fn is_regular_file(&self, path: &Path) -> bool {
        match fs::symlink_metadata(path) {
            Ok(meta) => meta.file_type().is_file(),
            Err(_) => false,
        }
    }

    fn process_pending_delete(&self) -> Result<(), StorageError> {
        let mut stmt = self.conn.prepare("SELECT image_path FROM pending_delete")?;
        let paths: Vec<String> = stmt
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for rel in paths {
            if self.is_referenced_in_items(&rel)? {
                continue;
            }
            let full = self.data_dir.join(&rel);
            if let Ok(meta) = fs::symlink_metadata(&full) {
                if rel.starts_with("images/")
                    && (meta.file_type().is_file() || meta.file_type().is_symlink())
                {
                    fs::remove_file(&full)?;
                }
            }
            self.conn.execute(
                "DELETE FROM pending_delete WHERE image_path = ?1",
                params![rel],
            )?;
        }
        Ok(())
    }

    fn is_referenced_in_items(&self, rel: &str) -> Result<bool, StorageError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM clipboard_items WHERE image_path = ?1",
            params![rel],
            |r| r.get(0),
        )?;
        Ok(count > 0)
    }

    fn remove_if_unreferenced(&self, rel: &str) {
        if self.is_referenced(rel).unwrap_or(true) {
            return;
        }
        let _ = fs::remove_file(self.data_dir.join(rel));
    }

    fn write_png_atomic(&self, hash: &str, bytes: &[u8]) -> Result<(), StorageError> {
        let images = self.data_dir.join("images");
        let target = images.join(format!("{hash}.png"));
        if let Ok(meta) = fs::symlink_metadata(&target) {
            if meta.file_type().is_symlink() {
                fs::remove_file(&target)?;
            } else if meta.file_type().is_file() {
                return Ok(());
            } else {
                return Err(StorageError::InvalidPng(
                    "destino não é arquivo regular".into(),
                ));
            }
        }
        let seq = self.tmp_seq.fetch_add(1, Ordering::Relaxed);
        let tmp = images.join(format!(".tmp-{}-{seq}-{hash}", std::process::id()));
        {
            let mut file = fs::File::create(&tmp)?;
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        restrict_file(&tmp)?;
        fs::rename(&tmp, &target)?;
        Ok(())
    }
}

fn parse_content_type(s: String) -> ContentType {
    match s.as_str() {
        "image" => ContentType::Image,
        _ => ContentType::Text,
    }
}

fn preview_text(text: &str) -> String {
    let mut lines = text.lines();
    let first = lines.next().unwrap_or("");
    match lines.next() {
        Some(second) => {
            let mut preview = format!("{first}\n{second}");
            if lines.next().is_some() {
                preview.push('…');
            }
            preview
        }
        None => first.to_string(),
    }
}

/// Lê apenas os bytes necessários para o chunk IHDR (24 bytes bastam).
fn png_header(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut file = fs::File::open(path).ok()?;
    let mut head = vec![0u8; 24];
    file.read_exact(&mut head).ok()?;
    Some(head)
}

fn png_dimensions(bytes: &[u8]) -> Result<(u32, u32), StorageError> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || &bytes[..8] != SIGNATURE {
        return Err(StorageError::InvalidPng("assinatura ausente".into()));
    }
    if u32::from_be_bytes(bytes[8..12].try_into().unwrap()) != 13 || &bytes[12..16] != b"IHDR" {
        return Err(StorageError::InvalidPng("chunk IHDR ausente".into()));
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    if width == 0 || height == 0 {
        return Err(StorageError::InvalidPng("dimensões zero".into()));
    }
    Ok((width, height))
}

fn validate_payload(
    payload: &ClipboardPayload,
    limits: &HistoryConfig,
) -> Result<(), StorageError> {
    match payload {
        ClipboardPayload::Text(text) => {
            if text.len() > limits.max_text_bytes {
                return Err(StorageError::LimitExceeded(format!(
                    "texto {} bytes > {}",
                    text.len(),
                    limits.max_text_bytes
                )));
            }
        }
        ClipboardPayload::Image {
            bytes,
            width,
            height,
        } => {
            if bytes.len() > limits.max_png_bytes {
                return Err(StorageError::LimitExceeded(format!(
                    "PNG {} bytes > {}",
                    bytes.len(),
                    limits.max_png_bytes
                )));
            }
            let (w, h) = png_dimensions(bytes)?;
            if (w, h) != (*width, *height) {
                return Err(StorageError::InvalidPng(
                    "dimensões informadas divergem do IHDR".into(),
                ));
            }
            if u64::from(w) * u64::from(h) > limits.max_pixels {
                return Err(StorageError::LimitExceeded(format!(
                    "{} pixels > {}",
                    u64::from(w) * u64::from(h),
                    limits.max_pixels
                )));
            }
        }
    }
    Ok(())
}

fn apply_quota(tx: &Transaction<'_>, limits: &HistoryConfig) -> Result<(), StorageError> {
    let mut stmt = tx.prepare(
        "SELECT id, image_path FROM clipboard_items
         WHERE is_pinned = 0 ORDER BY use_seq DESC LIMIT -1 OFFSET ?1",
    )?;
    let candidates: Vec<(ItemId, Option<String>)> = stmt
        .query_map(params![limits.max_recent], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<Result<_, _>>()?;
    for (id, image_path) in candidates {
        if let Some(rel) = image_path {
            tx.execute(
                "INSERT OR IGNORE INTO pending_delete (image_path) VALUES (?1)",
                params![rel],
            )?;
        }
        tx.execute("DELETE FROM clipboard_items WHERE id = ?1", params![id])?;
    }
    Ok(())
}

fn queue_deletions(tx: &Transaction<'_>, sql: &str) -> Result<usize, StorageError> {
    let mut stmt = tx.prepare(sql)?;
    let paths: Vec<String> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let count = paths.len();
    for rel in paths {
        tx.execute(
            "INSERT OR IGNORE INTO pending_delete (image_path) VALUES (?1)",
            params![rel],
        )?;
    }
    Ok(count)
}

fn is_generated_name(name: &str) -> bool {
    if name.len() == 68 && name.ends_with(".png") {
        return name[..64]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    }
    if let Some(rest) = name.strip_prefix(".tmp-") {
        return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    }
    false
}

#[cfg(unix)]
fn restrict_dir(path: &Path) -> Result<(), StorageError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

#[cfg(unix)]
fn restrict_file(path: &Path) -> Result<(), StorageError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(())
}

#[cfg(not(unix))]
fn restrict_dir(_path: &Path) -> Result<(), StorageError> {
    Ok(())
}

#[cfg(not(unix))]
fn restrict_file(_path: &Path) -> Result<(), StorageError> {
    Ok(())
}
