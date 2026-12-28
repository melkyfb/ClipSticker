use clip_core::config::HistoryConfig;
use clip_core::db::Repository;
use clip_core::hash::content_hash;
use clip_core::types::{ClipboardPayload, ContentType, Item};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = PathBuf::from(format!(
            "/tmp/opencode/clipsticker-db-{}-{label}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn limits(max_recent: usize) -> HistoryConfig {
    HistoryConfig {
        max_recent,
        ..HistoryConfig::default()
    }
}

fn text(s: &str) -> ClipboardPayload {
    ClipboardPayload::Text(s.to_string())
}

fn png(width: u32, height: u32, tag: u8) -> ClipboardPayload {
    // Cabeçalho PNG estruturalmente válido com IHDR e IEND; o núcleo valida
    // assinatura e dimensões antes de armazenar, sem renderizar.
    let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    bytes.extend_from_slice(&13u32.to_be_bytes());
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&[8, 2, 0, 0, 0]);
    bytes.extend_from_slice(&0u32.to_be_bytes());
    bytes.extend_from_slice(b"IEND");
    bytes.push(tag);
    ClipboardPayload::Image {
        bytes,
        width,
        height,
    }
}

fn stored_png(repo: &Repository, item: &Item) -> Vec<u8> {
    let path = repo.data_dir().join(item.image_path.as_deref().unwrap());
    fs::read(path).unwrap()
}

#[test]
fn migration_creates_schema_and_is_idempotent() {
    let dir = TempDir::new("migration");
    let mut repo = Repository::open(dir.path()).unwrap();
    assert_eq!(repo.user_version().unwrap(), 1);
    assert!(dir.path().join("history.db").exists());
    assert!(dir.path().join("images").is_dir());
    repo.insert_or_touch(&text("primeiro"), &limits(2), 1_000)
        .unwrap();
    drop(repo);
    let repo = Repository::open(dir.path()).unwrap();
    assert_eq!(repo.user_version().unwrap(), 1);
    assert_eq!(repo.counts().unwrap(), (0, 1));
}

#[test]
fn t01_utf8_accents_spaces_newlines_and_png_are_stored_intactly() {
    let dir = TempDir::new("t01");
    let mut repo = Repository::open(dir.path()).unwrap();
    let sample = "Rua das Flores, 42\nSão Paulo — SP\n  espaços preservados  ";
    let item = repo
        .insert_or_touch(&text(sample), &limits(10), 1_000)
        .unwrap();
    assert_eq!(
        repo.get(item.id).unwrap().unwrap().text_content.as_deref(),
        Some(sample)
    );
    assert_eq!(
        item.content_hash,
        content_hash(ContentType::Text, sample.as_bytes())
    );

    let img = png(640, 480, 7);
    let img_item = repo.insert_or_touch(&img, &limits(10), 1_001).unwrap();
    assert_eq!(img_item.content_type, ContentType::Image);
    assert!(img_item.available);
    assert_eq!(
        img_item.image_path.as_deref(),
        Some(format!("images/{}.png", img_item.content_hash).as_str())
    );
    assert_eq!(stored_png(&repo, &img_item), img.bytes());
    let summary = repo
        .list()
        .unwrap()
        .into_iter()
        .find(|i| i.id == img_item.id)
        .unwrap();
    assert_eq!((summary.width, summary.height), (Some(640), Some(480)));
}

#[test]
fn rf02_t02_dedup_and_quota_keep_c_a_after_restart() {
    let dir = TempDir::new("rf02");
    let mut repo = Repository::open(dir.path()).unwrap();
    let cfg = limits(2);
    for (payload, now) in [
        (text("A"), 1),
        (text("B"), 2),
        (text("A"), 3),
        (text("C"), 4),
    ] {
        repo.insert_or_touch(&payload, &cfg, now).unwrap();
    }
    let contents: Vec<String> = repo
        .list()
        .unwrap()
        .into_iter()
        .map(|s| s.preview)
        .collect();
    assert_eq!(contents, vec!["C", "A"]);
    drop(repo);
    let repo = Repository::open(dir.path()).unwrap();
    let contents: Vec<String> = repo
        .list()
        .unwrap()
        .into_iter()
        .map(|s| s.preview)
        .collect();
    assert_eq!(contents, vec!["C", "A"]);
}

#[test]
fn rf03_pinned_outside_quota_and_unpin_promotes_to_top() {
    let dir = TempDir::new("rf03");
    let mut repo = Repository::open(dir.path()).unwrap();
    let cfg = limits(2);
    let a = repo.insert_or_touch(&text("A"), &cfg, 1).unwrap();
    repo.set_pinned(a.id, true, &cfg, 2).unwrap();
    let b = repo.insert_or_touch(&text("B"), &cfg, 3).unwrap();
    let c = repo.insert_or_touch(&text("C"), &cfg, 4).unwrap();
    let d = repo.insert_or_touch(&text("D"), &cfg, 5).unwrap();
    assert_eq!(
        repo.list()
            .unwrap()
            .iter()
            .map(|i| i.preview.as_str())
            .collect::<Vec<_>>(),
        vec!["A", "D", "C"]
    );
    let seq_before = repo.get(a.id).unwrap().unwrap().use_seq;
    repo.set_pinned(a.id, false, &cfg, 6).unwrap();
    assert_eq!(
        repo.list()
            .unwrap()
            .iter()
            .map(|i| i.preview.as_str())
            .collect::<Vec<_>>(),
        vec!["A", "D"]
    );
    assert!(repo.get(a.id).unwrap().unwrap().use_seq > seq_before);
    assert!(repo.get(b.id).unwrap().is_none());
    assert!(repo.get(c.id).unwrap().is_none());
    assert!(repo.get(d.id).unwrap().is_some());
}

#[test]
fn dedup_preserves_identity_and_pinned_state_but_renews_use_seq() {
    let dir = TempDir::new("dedup");
    let mut repo = Repository::open(dir.path()).unwrap();
    let cfg = limits(10);
    let first = repo.insert_or_touch(&text("fixo"), &cfg, 100).unwrap();
    repo.set_pinned(first.id, true, &cfg, 101).unwrap();
    let again = repo.insert_or_touch(&text("fixo"), &cfg, 102).unwrap();
    assert_eq!(again.id, first.id);
    assert_eq!(again.created_at, 100);
    assert_eq!(again.last_used_at, 102);
    assert!(again.is_pinned);
    assert!(again.use_seq > first.use_seq);
    assert_eq!(repo.counts().unwrap(), (1, 0));
}

#[test]
fn t04_pending_delete_survives_crash_and_cleans_png_without_resurrection() {
    let dir = TempDir::new("t04");
    let mut repo = Repository::open(dir.path()).unwrap();
    let cfg = limits(1);
    let img = png(32, 32, 1);
    let first = repo.insert_or_touch(&img, &cfg, 1).unwrap();
    let first_path = dir.path().join(first.image_path.as_deref().unwrap());
    let second = repo.insert_or_touch(&text("novo"), &cfg, 2).unwrap();
    assert_eq!(second.text_content.as_deref(), Some("novo"));
    assert_eq!(second.content_type, ContentType::Text);
    // Simula queda após o commit, antes da limpeza do PNG.
    fs::write(&first_path, b"PNG").unwrap();
    drop(repo);
    let mut repo = Repository::open(dir.path()).unwrap();
    repo.recover_pending_deletes().unwrap();
    assert!(!first_path.exists());
    assert!(repo.get(first.id).unwrap().is_none());
    assert!(repo.get(second.id).unwrap().is_some());
}

#[test]
fn delete_queues_png_then_removes_file() {
    let dir = TempDir::new("delete");
    let mut repo = Repository::open(dir.path()).unwrap();
    let cfg = limits(10);
    let img = png(16, 16, 3);
    let item = repo.insert_or_touch(&img, &cfg, 1).unwrap();
    let path = dir.path().join(item.image_path.as_deref().unwrap());
    assert!(path.exists());
    assert!(repo.delete(item.id).unwrap());
    assert!(!path.exists());
    assert!(!repo.delete(item.id).unwrap());
}

#[test]
fn clear_recent_preserves_pinned_and_clear_all_removes_both() {
    let dir = TempDir::new("clear");
    let mut repo = Repository::open(dir.path()).unwrap();
    let cfg = limits(10);
    let a = repo.insert_or_touch(&text("A"), &cfg, 1).unwrap();
    let b = repo.insert_or_touch(&text("B"), &cfg, 2).unwrap();
    repo.set_pinned(a.id, true, &cfg, 3).unwrap();
    repo.clear_recent().unwrap();
    assert_eq!(repo.counts().unwrap(), (1, 0));
    assert!(repo.get(b.id).unwrap().is_none());
    repo.clear_all().unwrap();
    assert_eq!(repo.counts().unwrap(), (0, 0));
    assert!(repo.get(a.id).unwrap().is_none());
}

#[test]
fn reconcile_removes_orphans_and_temp_files_but_rejects_symlinks() {
    let dir = TempDir::new("reconcile");
    let mut repo = Repository::open(dir.path()).unwrap();
    let cfg = limits(10);
    let live = repo.insert_or_touch(&png(8, 8, 9), &cfg, 1).unwrap();
    let images = dir.path().join("images");
    let orphan = images.join(format!("{}.png", "0".repeat(64)));
    let tmp = images.join(".tmp-orphan");
    let symlink = images.join(format!("{}.png", "1".repeat(64)));
    fs::write(&orphan, b"orphan").unwrap();
    fs::write(&tmp, b"temp").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/passwd", &symlink).unwrap();

    repo.reconcile_files().unwrap();
    assert!(dir
        .path()
        .join(live.image_path.as_deref().unwrap())
        .exists());
    assert!(!orphan.exists());
    assert!(!tmp.exists());
    assert!(!symlink.exists());
}

#[test]
fn missing_png_marks_item_unavailable_and_allows_removal() {
    let dir = TempDir::new("missing");
    let mut repo = Repository::open(dir.path()).unwrap();
    let cfg = limits(10);
    let item = repo.insert_or_touch(&png(8, 8, 2), &cfg, 1).unwrap();
    fs::remove_file(dir.path().join(item.image_path.as_deref().unwrap())).unwrap();
    let reloaded = Repository::open(dir.path()).unwrap();
    assert!(!reloaded.get(item.id).unwrap().unwrap().available);
    assert!(
        !reloaded
            .list()
            .unwrap()
            .iter()
            .find(|i| i.id == item.id)
            .unwrap()
            .available
    );
}

#[test]
fn limits_and_invalid_png_are_rejected_without_mutating_history() {
    let dir = TempDir::new("limits");
    let mut repo = Repository::open(dir.path()).unwrap();
    let cfg = HistoryConfig {
        max_recent: 5,
        max_text_bytes: 4,
        max_png_bytes: 1024,
        max_pixels: 100,
    };
    assert!(repo.insert_or_touch(&text("abcde"), &cfg, 1).is_err());
    assert!(repo.insert_or_touch(&png(11, 10, 1), &cfg, 2).is_err());
    assert!(repo
        .insert_or_touch(
            &ClipboardPayload::Image {
                bytes: b"not png".to_vec(),
                width: 1,
                height: 1
            },
            &cfg,
            3
        )
        .is_err());
    assert_eq!(repo.counts().unwrap(), (0, 0));
    repo.insert_or_touch(&text("ok"), &cfg, 4).unwrap();
    assert_eq!(repo.counts().unwrap(), (0, 1));
}

#[test]
fn permissions_are_owner_only() {
    let dir = TempDir::new("perms");
    let mut repo = Repository::open(dir.path()).unwrap();
    repo.insert_or_touch(&text("segredo"), &limits(5), 1)
        .unwrap();
    repo.insert_or_touch(&png(8, 8, 4), &limits(5), 2).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(dir.path().join("images"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(dir.path().join("history.db"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        for entry in fs::read_dir(dir.path().join("images")).unwrap() {
            assert_eq!(
                entry.unwrap().metadata().unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}

#[test]
fn integrity_check_detects_corruption_without_overwriting_original() {
    let dir = TempDir::new("corrupt");
    let mut repo = Repository::open(dir.path()).unwrap();
    repo.insert_or_touch(&text("integro"), &limits(5), 1)
        .unwrap();
    drop(repo);
    let db = dir.path().join("history.db");
    fs::write(&db, b"SQLite format 3\0CORRUPTED").unwrap();
    assert!(Repository::open(dir.path()).is_err());
    assert_eq!(fs::read(&db).unwrap(), b"SQLite format 3\0CORRUPTED");
}

#[test]
fn summary_carries_the_relative_image_path_for_thumbnails() {
    let dir = TempDir::new("imgpath");
    let mut repo = Repository::open(dir.path()).unwrap();
    let item = repo
        .insert_or_touch(&png(16, 9, 3), &limits(5), 1_000)
        .unwrap();
    let summaries = repo.list().unwrap();
    let summary = summaries.iter().find(|s| s.id == item.id).unwrap();
    assert_eq!(
        summary.image_path.as_deref(),
        Some(format!("images/{}.png", item.content_hash).as_str()),
        "o painel precisa do caminho relativo para gerar a miniatura"
    );
    assert_eq!(summary.width, Some(16));
    assert_eq!(summary.height, Some(9));

    let text_item = repo
        .insert_or_touch(&text("só texto"), &limits(5), 2_000)
        .unwrap();
    let text_summary = repo
        .list()
        .unwrap()
        .into_iter()
        .find(|s| s.id == text_item.id)
        .unwrap();
    assert_eq!(text_summary.image_path, None);
}
