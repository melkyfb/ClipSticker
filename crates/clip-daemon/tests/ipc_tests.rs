use clip_daemon::ipc::{
    decode_line, encode, send_request, serve_once, socket_path, IpcError, Op, Request, Response,
};
use std::io::{BufRead, BufReader};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::Command;
use std::thread;

fn uid() -> u32 {
    unsafe { libc::getuid() }
}

#[test]
fn encode_and_decode_match_rfc_examples() {
    let req = Request {
        v: 1,
        id: 7,
        op: Op::Toggle,
        item: None,
    };
    let line = encode(&req);
    assert_eq!(line, r#"{"v":1,"id":7,"op":"toggle"}"#);
    assert_eq!(decode_line(&line).unwrap(), req);

    let response: Response =
        serde_json::from_str(r#"{"v":1,"id":7,"ok":true,"state":"open"}"#).unwrap();
    assert_eq!((response.v, response.id, response.ok), (1, 7, true));
    assert_eq!(response.state.as_deref(), Some("open"));
}

#[test]
fn all_ops_roundtrip() {
    for (op, expected) in [
        (Op::Toggle, "toggle"),
        (Op::Status, "status"),
        (Op::Pause, "pause"),
        (Op::Resume, "resume"),
        (Op::Clear, "clear"),
        (Op::ClearAll, "clear_all"),
        (Op::List, "list"),
    ] {
        let req = Request {
            v: 1,
            id: 1,
            op,
            item: None,
        };
        assert_eq!(
            encode(&req),
            format!(r#"{{"v":1,"id":1,"op":"{expected}"}}"#)
        );
        assert_eq!(decode_line(&encode(&req)).unwrap(), req);
    }
}

#[test]
fn rejects_oversized_line_and_invalid_payloads() {
    let big = format!(
        r#"{{"v":1,"id":1,"op":"toggle","pad":"{}"}}"#,
        "x".repeat(5000)
    );
    assert!(matches!(decode_line(&big), Err(IpcError::TooLarge)));
    assert!(matches!(
        decode_line("not-json"),
        Err(IpcError::InvalidJson(_))
    ));
    assert!(matches!(
        decode_line(r#"{"v":2,"id":7,"op":"toggle"}"#),
        Err(IpcError::UnsupportedVersion(_))
    ));
    assert!(matches!(
        decode_line(r#"{"v":1,"id":7,"op":"self_destruct"}"#),
        Err(IpcError::UnknownOp(_))
    ));
    assert!(matches!(
        decode_line(r#"{"v":1,"id":7,"op":"toggle","content":"segredo"}"#),
        Err(IpcError::InvalidJson(_))
    ));
    assert!(matches!(
        decode_line(r#"{"v":1,"id":7}"#),
        Err(IpcError::InvalidJson(_))
    ));
}

#[test]
fn list_and_activate_carry_only_ids_and_summaries() {
    let list = Request {
        v: 1,
        id: 11,
        op: Op::List,
        item: None,
    };
    assert_eq!(encode(&list), r#"{"v":1,"id":11,"op":"list"}"#);
    assert_eq!(decode_line(&encode(&list)).unwrap(), list);

    let activate = Request {
        v: 1,
        id: 12,
        op: Op::Activate,
        item: Some(42),
    };
    assert_eq!(
        encode(&activate),
        r#"{"v":1,"id":12,"op":"activate","item":42}"#
    );
    assert_eq!(decode_line(&encode(&activate)).unwrap(), activate);

    // Sem ID não há o que ativar, e `list` não aceita ID.
    assert!(matches!(
        decode_line(r#"{"v":1,"id":13,"op":"activate"}"#),
        Err(IpcError::InvalidJson(_))
    ));
    assert!(matches!(
        decode_line(r#"{"v":1,"id":14,"op":"list","item":1}"#),
        Err(IpcError::InvalidJson(_))
    ));
    assert!(matches!(
        decode_line(r#"{"v":1,"id":15,"op":"toggle","item":1}"#),
        Err(IpcError::InvalidJson(_))
    ));

    // A resposta de `list` traz resumos, nunca conteúdo integral.
    let line = r#"{"v":1,"id":11,"ok":true,"items":[{"id":1,"content_type":"text","preview":"a","width":null,"height":null,"is_pinned":false,"created_at":1,"last_used_at":1,"use_seq":1,"available":true}]}"#;
    let response = serde_json::from_str::<Response>(line).unwrap();
    let items = response.items.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].preview, "a");
}

#[test]
fn socket_path_is_inside_xdg_runtime_dir() {
    let dir = std::env::temp_dir().join(format!("clipsticker-ipc-path-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let prev = std::env::var_os("XDG_RUNTIME_DIR");
    std::env::set_var("XDG_RUNTIME_DIR", &dir);
    assert_eq!(socket_path(), dir.join("clipsticker"));
    match prev {
        Some(v) => std::env::set_var("XDG_RUNTIME_DIR", v),
        None => std::env::remove_var("XDG_RUNTIME_DIR"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn serve_once_enforces_peer_uid_and_answers_request() {
    let dir =
        std::env::temp_dir().join(format!("clipsticker-ipc-{}-{}", uid(), std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("clipsticker");
    let listener = UnixListener::bind(&path).unwrap();
    let expected = uid();

    let server = thread::spawn(move || {
        serve_once(&listener, expected, |req| Response {
            v: 1,
            id: req.id,
            ok: true,
            state: Some("open".into()),
            status: None,
            items: None,
            error: None,
        })
    });
    let response = send_request(
        &path,
        &Request {
            v: 1,
            id: 7,
            op: Op::Toggle,
            item: None,
        },
    )
    .unwrap();
    assert_eq!(response.state.as_deref(), Some("open"));
    assert_eq!(response.id, 7);
    server.join().unwrap().unwrap();

    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    let server = thread::spawn(move || {
        serve_once(&listener, expected + 1, |_| Response {
            v: 1,
            id: 0,
            ok: false,
            state: None,
            status: None,
            items: None,
            error: None,
        })
    });
    let err = send_request(
        &path,
        &Request {
            v: 1,
            id: 8,
            op: Op::Status,
            item: None,
        },
    )
    .unwrap_err();
    assert!(
        matches!(err, IpcError::PeerUidMismatch)
            || matches!(&err, IpcError::Io(e) if e.kind() == std::io::ErrorKind::ConnectionReset),
        "{err:?}"
    );
    assert!(matches!(
        server.join().unwrap(),
        Err(IpcError::PeerUidMismatch)
    ));

    // O servidor também deve encerrar a conexão sem responder ao par não autorizado.
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    let server =
        thread::spawn(move || serve_once(&listener, expected + 1, |_| panic!("não deve tratar")));
    let mut stream = UnixStream::connect(&path).unwrap();
    use std::io::Write;
    let _ = writeln!(
        stream,
        "{}",
        encode(&Request {
            v: 1,
            id: 9,
            op: Op::Status,
            item: None,
        })
    );
    let mut line = String::new();
    let n = BufReader::new(&stream).read_line(&mut line).unwrap_or(0);
    assert_eq!(n, 0);
    assert!(line.is_empty());
    assert!(matches!(
        server.join().unwrap(),
        Err(IpcError::PeerUidMismatch)
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn serve_once_rejects_oversized_stream_line() {
    let dir = std::env::temp_dir().join(format!(
        "clipsticker-ipc-big-{}-{}",
        uid(),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("clipsticker");
    let listener = UnixListener::bind(&path).unwrap();
    let server = thread::spawn(move || serve_once(&listener, uid(), |_| panic!("não deve tratar")));
    let mut stream = UnixStream::connect(&path).unwrap();
    use std::io::Write;
    writeln!(stream, "{}", "x".repeat(5000)).unwrap();
    assert!(matches!(server.join().unwrap(), Err(IpcError::TooLarge)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_status_without_daemon_fails_with_1_and_bad_arg_with_2() {
    let dir =
        std::env::temp_dir().join(format!("clipsticker-cli-{}-{}", uid(), std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bin = env!("CARGO_BIN_EXE_clipsticker");

    let status = Command::new(bin)
        .arg("status")
        .env("XDG_RUNTIME_DIR", &dir)
        .output()
        .unwrap();
    assert_eq!(status.status.code(), Some(1));
    assert!(!status.stderr.is_empty());

    let invalid = Command::new(bin)
        .arg("comando-inexistente")
        .env("XDG_RUNTIME_DIR", &dir)
        .output()
        .unwrap();
    assert_eq!(invalid.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&dir);
}
