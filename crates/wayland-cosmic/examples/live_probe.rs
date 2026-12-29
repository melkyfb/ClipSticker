//! Sonda o backend vivo: conecta, observa a seleção e lê uma oferta; ou publica
//! um texto e observa o eco.
//!
//! Uso: `cargo run -p wayland-cosmic --example live_probe [publish texto]`

use clip_backends::traits::{BackendSet, ClipboardProvider};
use clip_core::types::{ClipboardEvent, ClipboardPayload, ContentType, Item};
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn main() {
    let mut args = std::env::args().skip(1);
    let publish_text = match args.next().as_deref() {
        Some("publish") => Some(args.collect::<Vec<_>>().join(" ")),
        _ => None,
    };

    let mut backend = match wayland_cosmic::live::LiveConnection::connect() {
        Ok(backend) => backend,
        Err(err) => {
            println!("falha ao conectar: {err:?}");
            std::process::exit(1);
        }
    };
    println!("capacidades: {:?}", backend.capabilities());
    let (tx, rx) = mpsc::channel();
    if let Err(err) = backend.watch(tx) {
        println!("watch falhou: {err:?}");
        return;
    }

    if let Some(text) = publish_text {
        let item = Item {
            id: 9999,
            content_type: ContentType::Text,
            text_content: Some(text.clone()),
            image_path: None,
            content_hash: "probe".into(),
            is_pinned: false,
            created_at: 0,
            last_used_at: 0,
            use_seq: 0,
            available: true,
        };
        match backend.publish(&item) {
            Ok(offer) => println!("publicado como {offer:?}"),
            Err(err) => println!("publicar falhou: {err:?}"),
        }
    }

    println!("aguardando ofertas (6 s)…");
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(6) {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(event) => {
                println!("evento: {event:?}");
                if let ClipboardEvent::Offer { generation, .. } = event {
                    match backend.read_current(generation) {
                        Ok((offer, payload)) => match payload {
                            ClipboardPayload::Text(text) => {
                                println!(
                                    "oferta {offer:?} → texto {} bytes: {:?}",
                                    text.len(),
                                    text.chars().take(60).collect::<String>()
                                );
                            }
                            other => println!("oferta {offer:?} → {other:?}"),
                        },
                        Err(err) => println!("leitura falhou: {err:?}"),
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                println!("thread do backend terminou");
                return;
            }
            Err(_) => {}
        }
    }
}
