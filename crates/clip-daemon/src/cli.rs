//! Interface de linha de comando do ClipSticker (RFC §08).

use crate::ipc::{send_request, socket_path, Op, Request, Response};
use clap::{Parser, Subcommand};
use std::io::{self, Write};

#[derive(Debug, Parser)]
#[command(
    name = "clipsticker",
    version,
    about = "Gerenciador local de área de transferência"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Inicia a instância única da sessão gráfica.
    Daemon,
    /// Abre ou fecha o painel.
    Toggle,
    /// Mostra versão, capacidades, pausa, contagens e última classe de erro.
    Status,
    /// Suspende novas capturas.
    Pause,
    /// Retoma novas capturas sem importar a seleção atual retroativamente.
    Resume,
    /// Limpa recentes e preserva fixados; --all exclui as duas seções.
    Clear {
        #[arg(long, help = "Exclui também os fixados")]
        all: bool,
        #[arg(long, help = "Confirma --all sem diálogo interativo")]
        yes: bool,
    },
}

/// Executa a CLI e devolve o código de saída: 0 sucesso, 1 falha operacional.
pub fn run_cli(cli: Cli) -> i32 {
    match cli.command {
        Command::Daemon => match crate::daemon::run_default_daemon() {
            Ok(()) => 0,
            Err(err) => {
                eprintln!("clipsticker daemon: {err}");
                1
            }
        },
        Command::Clear {
            all: true,
            yes: false,
        } => {
            if !confirm_clear_all() {
                eprintln!("Operação cancelada.");
                return 1;
            }
            dispatch(Op::ClearAll)
        }
        Command::Clear {
            all: true,
            yes: true,
        } => dispatch(Op::ClearAll),
        Command::Clear { all: false, .. } => dispatch(Op::Clear),
        Command::Toggle => dispatch(Op::Toggle),
        Command::Status => match dispatch_response(Op::Status) {
            Ok(resp) => {
                if let Some(status) = resp.status {
                    println!("{status}");
                } else if let Some(err) = resp.error {
                    eprintln!("clipsticker: {err}");
                    return 1;
                }
                0
            }
            Err(code) => code,
        },
        Command::Pause => dispatch(Op::Pause),
        Command::Resume => dispatch(Op::Resume),
    }
}

fn confirm_clear_all() -> bool {
    print!("Excluir fixados e recentes? [s/N] ");
    let _ = io::stdout().flush();
    let mut answer = String::new();
    if io::stdin().read_line(&mut answer).is_err() {
        return false;
    }
    matches!(answer.trim().to_ascii_lowercase().as_str(), "s" | "sim")
}

fn dispatch(op: Op) -> i32 {
    match dispatch_response(op) {
        Ok(resp) => {
            if resp.ok {
                0
            } else {
                eprintln!(
                    "clipsticker: {}",
                    resp.error.unwrap_or_else(|| "falha".into())
                );
                1
            }
        }
        Err(code) => code,
    }
}

fn dispatch_response(op: Op) -> Result<Response, i32> {
    let path = socket_path();
    let req = Request {
        v: 1,
        id: 1,
        op,
        item: None,
    };
    match send_request(&path, &req) {
        Ok(resp) if resp.ok => Ok(resp),
        Ok(resp) => Ok(resp),
        Err(err) => {
            eprintln!("clipsticker: serviço indisponível ({err})");
            Err(1)
        }
    }
}
