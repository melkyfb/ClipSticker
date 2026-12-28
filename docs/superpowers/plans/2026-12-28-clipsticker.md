# ClipSticker Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Implementar o ClipSticker 0.1.0 completo conforme RFC 001: workspace Rust, persistência SQLite, daemon com CLI/IPC, backends de plataforma e painel GTK4 acessível.

**Architecture:** `clip-core` mantém tipos, validação, configuração, política, layout e repositório SQLite sem dependência de toolkit. `clip-daemon` é a instância única: observa eventos de `clip-backends`, serializa mutações em fila própria e atende CLI/IPC. `clip-ui` é uma superfície GTK4 efêmera que recebe resumos e pede o conteúdo integral só na ativação; `wayland-cosmic` e `x11` implementam os contratos de plataforma compilados no workspace.

**Tech Stack:** Rust 1.101+, `rusqlite` (bundled), `serde`/`serde_json`/`toml`, `sha2`, `clap`, `thiserror`, `gtk4` + `gtk4-layer-shell`, `wayland-client`, `x11rb` (futuro), CSS/GTK tokens do design system Minimalism & Swiss.

**Spec:** `docs/superpowers/specs/2026-12-28-clipsticker-design.md` e `/home/melkyfb/Downloads/ClipSticker.pdf` (RFC 001, apêndices A e B).

## Global Constraints
- `max_recent ≥ 1`; limites iniciais: 1 MiB por texto, 10 MiB por PNG, 16.000.000 pixels.
- Hash: SHA-256 sobre `tipo_canônico_em_ASCII || 0x00 || bytes`, minúsculo, 64 hex.
- Tempos UTC em ms desde a época Unix; `use_seq` começa em 1 e é estritamente crescente.
- Caminhos: `XDG_DATA_HOME/clipsticker` (padrão `~/.local/share/clipsticker`), `history.db`, `images/<hash>.png`, `pending_delete`; `XDG_CONFIG_HOME/clipsticker/config.toml`; socket `XDG_RUNTIME_DIR/clipsticker`.
- Permissões: diretórios `0700`, arquivos de dados `0600`; sem logs de conteúdo, hash ou título de janela.
- IPC: uma mensagem JSON por linha, `v:1`, `id`, `ok`, máximo 4 KiB, validação de uid do par, sem conteúdo no protocolo.
- Códigos de saída CLI: `0` sucesso, `1` falha operacional, `2` argumentos inválidos.
- Painel: margem `m = 12`, `offset_y = 24`, `abaixo = y + altura + 24`, `acima = y - h - 12`, `esquerda = clamp(x, m, W - w - m)`; prévia de texto limitada a 2 linhas; `p95 < 50 ms` para abertura com daemon aquecido.
- Sem HTML, OCR, sincronização, plugins dinâmicos, criptografia própria, telemetria, `ydotool` nem dispositivos virtuais de entrada.

## Review Focus
1. **Sequência de cópias duplicadas com cota cheia (RF02/T02)** — copiar A, B, A, C com `max_recent=2` deve resultar em C, A após reinício; teste em `db.rs::retention_dedup_restart`.
2. **Falha entre commit e remoção de PNG (RF04/T04)** — `pending_delete` deve reprocessar na próxima partida sem ressuscitar o item; teste em `db.rs::pending_delete_recovery`.
3. **Pausa durante leitura e filtro com origem desconhecida (RF09/T10)** — nenhuma gravação indevida e cancelamento de leituras pendentes; teste em `daemon.rs::pause_cancels_inflight_read` e `policy.rs::unknown_source_filters`.
4. **Troca de foco antes da colagem automática (RF05/T06)** — `VerifiedTarget` expirado impede qualquer tecla; teste em `daemon.rs::focus_change_blocks_auto_paste`.
5. **Configuração inválida ou sintaxe TOML malformada (§07)** — iniciar com captura pausada e nomear a chave inválida, nunca ignorar restrição de privacidade; teste em `config.rs::invalid_privacy_key_fails_closed`.

---

### Task 1: Scaffolding do workspace e Git inicial

**Files:**
- Create: `Cargo.toml`, `rust-toolchain.toml`, `.gitignore`, `.gitattributes`, `README.md`, `.github/workflows/ci.yml`
- Create: `crates/{clip-core,clip-daemon,clip-ui,clip-backends,wayland-cosmic,x11}/Cargo.toml` e `src/lib.rs` (ou `main.rs`) mínimos
- Create: `docs/config.example.toml` (cópia do Apêndice B), `docs/migration.sql` (cópia do Apêndice A)

**Interfaces:**
- Produces: workspace com `members = ["crates/*"]`, `default-members = ["crates/clip-core", "crates/clip-backends", "crates/clip-daemon"]`, `resolver = "2"`; versão `0.1.0`, edition `2021`.

- [ ] **Step 1: Criar `Cargo.toml` raiz, toolchain e manifests de cada crate** com dependências pinadas por versão compatível e `rusqlite = { version = "0.32", features = ["bundled"] }` em `clip-core`.
- [ ] **Step 2: Rodar `cargo metadata --no-deps --format-version 1`** e verificar os 6 membros e `default-members`.
- [ ] **Step 3: Criar `.gitignore`, `.gitattributes`, `README.md` inicial, `docs/migration.sql` e `docs/config.example.toml`** transcrevendo literalmente os apêndices A e B do RFC.
- [ ] **Step 4: Criar `.github/workflows/ci.yml`** com `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (com `gtk4` devlibs no runner Ubuntu).
- [ ] **Step 5: Inicializar git** (`git init -b main`) e commitar.

### Task 2: `clip-core` — tipos, hash e configuração

**Files:**
- Create: `crates/clip-core/src/{lib.rs,types.rs,hash.rs,config.rs,error.rs}`
- Test: `crates/clip-core/tests/config_tests.rs`, `crates/clip-core/tests/hash_tests.rs`

**Interfaces:**
- Consumes: Apêndice B (`docs/config.example.toml`).
- Produces:
  - `types::{Item, ItemId, ItemSummary, ContentType, ClipboardPayload, OfferId, Anchor, Rect, Size, PanelPlacement, Shortcut, VerifiedTarget, ClipboardEvent, BackendError, Capabilities, Status, PasteMode, Theme, AnchorMode, UnknownSourcePolicy}`
  - `hash::content_hash(content_type: ContentType, bytes: &[u8]) -> String`
  - `config::{Config, HistoryConfig, UiConfig, ShortcutConfig, PasteConfig, PrivacyConfig, default_config, load_config(path: &Path) -> Result<Config, ConfigError>, parse_config(toml_text: &str) -> Result<Config, ConfigError>}`
  - `error::{CoreError, ConfigError}` com `ConfigError::InvalidKey { key: String, reason: String }`.

- [ ] **Step 1: Escrever testes que falham** para `content_hash` (vetores conhecidos, distinção por tipo, preservação de espaços/quebras) e `parse_config` (padrões do Apêndice B, `max_recent=0`, `theme="neon"`, `unknown_source="skip"` com filtros, chave desconhecida).
- [ ] **Step 2: Rodar `cargo test -p clip-core`** e confirmar falha por símbolos ausentes.
- [ ] **Step 3: Implementar `types.rs`, `hash.rs`, `error.rs` e `config.rs`** com `serde` estrito (`deny_unknown_fields`), valores padrão do RFC e validação que retorna `InvalidKey` com o nome da chave.
- [ ] **Step 4: Rodar `cargo test -p clip-core`** e confirmar PASS.
- [ ] **Step 5: Commit.**

### Task 3: `clip-core` — repositório SQLite, retenção e recuperação

**Files:**
- Create: `crates/clip-core/src/db.rs`
- Test: `crates/clip-core/tests/db_tests.rs`

**Interfaces:**
- Consumes: `types::*`, `hash::content_hash`, `config::HistoryConfig`, `docs/migration.sql`.
- Produces: `db::{Repository, StorageError}` com:
  - `Repository::open(data_dir: &Path) -> Result<Self, StorageError>` (cria dir `0700`, abre `history.db` com `0600`, executa migração idempotente, cria `images/`)
  - `insert_or_touch(&mut self, payload: &ClipboardPayload, limits: &HistoryConfig, now_ms: i64) -> Result<Item, StorageError>`
  - `list(&self) -> Result<Vec<ItemSummary>, StorageError>`, `get(&self, id: ItemId) -> Result<Option<Item>, StorageError>`
  - `set_pinned(&mut self, id: ItemId, pinned: bool, limits: &HistoryConfig, now_ms: i64) -> Result<Option<Item>, StorageError>`
  - `touch(&mut self, id: ItemId, now_ms: i64) -> Result<Option<Item>, StorageError>`
  - `delete(&mut self, id: ItemId) -> Result<bool, StorageError>`, `clear_recent(&mut self) -> Result<(), StorageError>`, `clear_all(&mut self) -> Result<(), StorageError>`
  - `recover_pending_deletes(&mut self) -> Result<(), StorageError>`, `reconcile_files(&mut self) -> Result<(), StorageError>`
  - `counts(&self) -> Result<(usize, usize), StorageError>`, `integrity_check(&self) -> Result<(), StorageError>`
  - `next_use_seq(&self) -> Result<i64, StorageError>`.

- [ ] **Step 1: Escrever testes que falham** cobrindo: migração em banco vazio e `user_version=1`; T01 (UTF-8 acentuado, espaços, linhas, PNG); RF02/T02 (A,B,A,C com limite 2 → C,A e persistência após reabertura); RF03 (fixado fora da cota, `set_pinned(false)` promove ao topo e reaplica cota); T04 (`pending_delete` sobrevive a crash simulado e limpa PNG sem ressuscitar item); deduplicação preserva `id`/`created_at`/`is_pinned` e renova `use_seq`; `reconcile_files` remove órfãos/temporários e rejeita symlink; `integrity_check` detecta corrupção sem sobrescrever original; limites de texto/PNG/pixels e permissões `0700`/`0600`.
- [ ] **Step 2: Rodar `cargo test -p clip-core`** e confirmar falha.
- [ ] **Step 3: Implementar `db.rs`** executando `docs/migration.sql` via `include_str!`, escrita temporária + rename atômico em `images/`, transação única para upsert + cota + `pending_delete`, limpeza pós-commit sob o mesmo escritor, `use_seq = max+1` começando em 1.
- [ ] **Step 4: Rodar `cargo test -p clip-core`** e confirmar PASS.
- [ ] **Step 5: Commit.**

### Task 4: `clip-core` — política de captura e posicionamento do painel

**Files:**
- Create: `crates/clip-core/src/{policy.rs,layout.rs}`
- Test: `crates/clip-core/tests/policy_tests.rs`, `crates/clip-core/tests/layout_tests.rs`

**Interfaces:**
- Consumes: `types::*`, `config::PrivacyConfig`.
- Produces:
  - `policy::{should_capture(source_app_id: Option<&str>, config: &PrivacyConfig) -> bool, default_selection(summaries: &[ItemSummary]) -> Option<ItemId>, move_selection(summaries: &[ItemSummary], current: Option<ItemId>, delta: isize) -> Option<ItemId>, neighbour_after_delete(...)}`
  - `layout::{compute_panel_position(output: Rect, margin: i32, offset_y: i32, anchor: Option<Anchor>, panel: Size) -> PanelPlacement}`.

- [ ] **Step 1: Escrever testes que falham** para: `ignored_app_ids` exato, `unknown_source` (`skip` / `skip_if_filtered` / `allow`), seleção inicial (recente mais novo; sem recentes → primeiro fixado; vazio → None), navegação sem circular nas pontas, neighbors após delete, e o exemplo do RFC §05 (1280×720, painel 360×300, caret `(1200,650,20)` → `(908,338)`), margens, lateral e sobreposição parcial.
- [ ] **Step 2: Rodar `cargo test -p clip-core`** e confirmar falha.
- [ ] **Step 3: Implementar `policy.rs` e `layout.rs`** seguindo a fórmula e a ordem de preferência do RFC (abaixo → acima → lateral com mais espaço → sobreposição parcial).
- [ ] **Step 4: Rodar `cargo test -p clip-core`** e confirmar PASS.
- [ ] **Step 5: Commit.**

### Task 5: `clip-backends` — contratos e adaptador simulado

**Files:**
- Create: `crates/clip-backends/src/{lib.rs,traits.rs,mock.rs}`
- Test: `crates/clip-backends/tests/mock_tests.rs`

**Interfaces:**
- Consumes: `clip_core::types::*`.
- Produces:
  - `traits::{ClipboardProvider, AnchorProvider, PasteInjector, BackendSet}` com as assinaturas conceituais do RFC §04 (`watch(&mut self, events: Sender<ClipboardEvent>) -> Result<(), BackendError>`, `publish(&mut self, item: &Item) -> Result<OfferId, BackendError>`, `locate(&self) -> Result<Option<Anchor>, BackendError>`, `paste(&mut self, target: &VerifiedTarget, keys: Shortcut) -> Result<(), BackendError>`) e `capabilities(&self) -> Capabilities`.
  - `mock::{MockBackend, MockController}` com injeção determinística de `ClipboardEvent`, `offer_id` gerado, registro de publicações e teclas enviadas, simulação de `focus_changed`, `permission_denied`, `disconnected`, `missing_resource`, `timeout`, `invalid_offer`.

- [ ] **Step 1: Escrever testes que falham** para oferta → publicação → `OfferId`, perda de foco invalidando `VerifiedTarget`, erro de permissão e reconexão atualizando capacidades.
- [ ] **Step 2: Rodar `cargo test -p clip-backends`** e confirmar falha.
- [ ] **Step 3: Implementar traits e `MockBackend`** com canais `std::sync::mpsc` e estado `Arc<Mutex<_>>` (sem dependência de runtime assíncrono).
- [ ] **Step 4: Rodar `cargo test -p clip-backends`** e confirmar PASS.
- [ ] **Step 5: Commit.**

### Task 6: `clip-daemon` — CLI e protocolo IPC

**Files:**
- Create: `crates/clip-daemon/src/{main.rs,cli.rs,ipc.rs}`
- Test: `crates/clip-daemon/tests/ipc_tests.rs`

**Interfaces:**
- Consumes: `clip_core::types::Status`.
- Produces:
  - `ipc::{Op, Request, Response, socket_path() -> PathBuf, encode(&Request) -> String, decode_line(&str) -> Result<Request, IpcError>, serve_once(...), send_request(path: &Path, req: &Request) -> Result<Response, IpcError>}` com `Op::{Toggle, Status, Pause, Resume, Clear, ClearAll}` e `IpcError::{TooLarge, InvalidJson, UnsupportedVersion, UnknownOp, PeerUidMismatch, Io}`.
  - `cli::{Cli, run_cli(cli: Cli) -> i32}` com subcomandos `daemon`, `toggle`, `status`, `pause`, `resume`, `clear`, `clear --all`; `clear --all` exige confirmação interativa (`--yes` para não-interativo).

- [ ] **Step 1: Escrever testes que falham** para encode/decode de `{"v":1,"id":7,"op":"toggle"}` e `{"v":1,"id":7,"ok":true,"state":"open"}`, rejeição de linha > 4 KiB, `v != 1`, op desconhecida, uid do par diferente, e diálogo de socket em `XDG_RUNTIME_DIR`.
- [ ] **Step 2: Rodar `cargo test -p clip-daemon`** e confirmar falha.
- [ ] **Step 3: Implementar `ipc.rs` e `cli.rs`** com `clap` e `UnixStream`/`UnixListener`, `SO_PEERCRED`/`local_uid` via `libc`, `serde_json`, limite 4 KiB e códigos de saída 0/1/2.
- [ ] **Step 4: Rodar `cargo test -p clip-daemon`** e confirmar PASS, incluindo chamada real a `clipsticker status` sem daemon (erro operacional 1) e argumento inválido (2).
- [ ] **Step 5: Commit.**

### Task 7: `clip-daemon` — evento, fila de escrita, pausa e colagem

**Files:**
- Create: `crates/clip-daemon/src/{daemon.rs,state.rs}`
- Test: `crates/clip-daemon/tests/session_tests.rs`

**Interfaces:**
- Consumes: `clip_core::{db::Repository, config::Config, policy, types::*}`, `clip_backends::{traits::BackendSet, mock::MockBackend}`, `crate::ipc`.
- Produces:
  - `daemon::{Daemon, DaemonConfig, run_daemon(cfg: DaemonConfig) -> Result<(), DaemonError>}`
  - `state::{Engine, EngineEvent, EngineResponse}` — núcleo testável sem socket: `handle_capture(offer: OfferId, payload: ClipboardPayload, source_app_id: Option<&str>, generation: u64)`, `set_paused(bool)`, `activate(id: ItemId, generation: u64)`, `status()`, `clear(recent_only: bool)`.

- [ ] **Step 1: Escrever testes que falham** integrando `Engine` + `Repository` + `MockBackend`: RF01 (captura com painel fechado), T05 (eco próprio ignorado; cópia externa idêntica renova recência), RF09/T10 (pausa cancela leitura em voo e bloqueia novas gravações; retomada não captura seleção já presente), RF05/T06 (troca de foco antes do envio automático → zero teclas; modo `copy` → uma publicação sem `paste`; modo `auto` com destino verificado → exatamente uma tecla), `terminal_binding` para terminal reconhecido, e erro de publicação mantém seleção visual.
- [ ] **Step 2: Rodar `cargo test -p clip-daemon`** e confirmar falha.
- [ ] **Step 3: Implementar `state.rs` e `daemon.rs`** com fila serializada de mutações, geração por leitura, `OfferId` para eco, `VerifiedTarget` expirável, bloqueio de segunda ativação pendente, `recover_pending_deletes` + `reconcile_files` na partida e servidor IPC com instância única.
- [ ] **Step 4: Rodar `cargo test -p clip-daemon`** e confirmar PASS.
- [ ] **Step 5: Commit.**

### Task 8: `clip-ui` — painel GTK4, design system e acessibilidade

**Files:**
- Create: `crates/clip-ui/Cargo.toml`, `src/{lib.rs,main.rs,panel.rs,theme.css,thumbnails.rs,ipc_ui.rs}`
- Test: `crates/clip-ui/tests/ui_logic_tests.rs` (lógica pura: seleção por ID, resumos, comportamento de clique nos botões, formatação de prévia)

**Interfaces:**
- Consumes: `clip_core::{types::*, layout::compute_panel_position, policy::*}`; mensagens IPC do daemon.
- Produces: `panel::{Panel, PanelMessage, build_window(...) -> Panel}`, `thumbnails::decode_thumbnail(bytes: &[u8], max_pixels: u32) -> Result<Vec<u8>, ThumbError>`.

- [ ] **Step 1: Escrever testes que falham** para formatação de prévia (máximo 2 linhas, sem alterar conteúdo integral), seleção por ID estável ao fixar/desafixar e clique em botão não ativar linha.
- [ ] **Step 2: Rodar `cargo test -p clip-ui`** (ou verificar falha por ausência de devlibs GTK4, registrando o limite do ambiente).
- [ ] **Step 3: Implementar o painel GTK4 + `gtk4-layer-shell`** com CSS de tokens (tema system/light/dark, `#1E3A5F`, `#192134`, `#059669`, `#94A3B8`, `#DC2626`, Inter, cantos arredondados, transparência discreta, foco visível ≥2px, reduced-motion), `ListBox` com seções Fixados/Recentes, rótulos acessíveis e estado de fixação por forma+texto, `Esc`/↑/↓/Enter/`Ctrl+P`/`Delete`/`Tab`, estados vazio e de erro de captura separados, e miniaturas geradas fora da thread gráfica.
- [ ] **Step 4: Rodar `cargo fmt --all -- --check` e `cargo test -p clip-ui`** onde GTK4 devlibs existirem; nesta máquina, validar sintaxe com `rustfmt --check` e documentar o bloqueio de build.
- [ ] **Step 5: Commit.**

### Task 9: Adaptadores `wayland-cosmic` e `x11`

**Files:**
- Create: `crates/wayland-cosmic/src/{lib.rs,data_control.rs,layer.rs,probe.rs}`, `crates/x11/src/{lib.rs,backend.rs}`
- Test: `crates/wayland-cosmic/tests/probe_tests.rs` (classificação de capacidades a partir de interfaces anunciadas vs. autorização)

**Interfaces:**
- Consumes: `clip_backends::traits::*`, `clip_core::types::{Capabilities, BackendError}`.
- Produces: `wayland_cosmic::{CosmicBackend, probe_capabilities(interfaces: &[String], authorized: &[String]) -> Capabilities}`, `x11::{X11Backend, probe_capabilities(extensions: &[String]) -> Capabilities}`.

- [ ] **Step 1: Escrever testes que falham** para `probe_capabilities`: interface anunciada sem autorização ≠ capacidade ativa; reconexão reavalia; `XWayland` não garante acesso a clientes nativos.
- [ ] **Step 2: Rodar `cargo test -p wayland-cosmic`** e confirmar falha.
- [ ] **Step 3: Implementar os adaptadores** com `ext-data-control-v1`/`wlr-data-control`, `zwlr_layer_shell_v1`, AT-SPI opcional e `x11rb` (XFixes/XQueryPointer/XTest), documentando que o layer-shell é exercitado via `gtk4-layer-shell` e que colagem automática só é habilitada com destino verificado.
- [ ] **Step 4: Rodar `cargo test -p wayland-cosmic`** e confirmar PASS; `cargo fmt --all -- --check`.
- [ ] **Step 5: Commit.**

### Task 10: Documentação operacional, testes de sessão e entrega final

**Files:**
- Create: `README.md` (completo), `docs/{INSTALL.md,TROUBLESHOOTING.md,CONTRIBUTING.md,TEST-PLAN.md,SECURITY.md}`, `LICENSE-NOTICE.md`, `examples/clipsticker.toml`, `scripts/session-smoke.sh`
- Modify: `.github/workflows/ci.yml` (se necessário)

**Interfaces:**
- Consumes: RFC 001 seções 02, 07–11 e tudo implementado.

- [ ] **Step 1: Escrever `README.md`** com visão geral, arquitetura, status honesto (MVP, sem instalador, colagem automática condicionada), atalho `Super+V` no COSMIC, tabela CLI, exemplos de IPC e limitações.
- [ ] **Step 2: Escrever `docs/INSTALL.md`** (dependências GTK4/layer-shell, build, atalho no COSMIC, verificação com texto fictício, backup/restauração) e `docs/TROUBLESHOOTING.md` (tabela de sintomas do RFC §09).
- [ ] **Step 3: Escrever `docs/TEST-PLAN.md`** com T01–T12, protocolo de medição de abertura (100 aberturas, p95 < 50 ms) e matriz de ambientes; `docs/CONTRIBUTING.md` com fluxo de backend e CI; `docs/SECURITY.md` com canal privado e política de dados sensíveis; `LICENSE-NOTICE.md` registrando a escolha pendente MIT vs GPL-3.0.
- [ ] **Step 4: Criar `scripts/session-smoke.sh`** que valida `daemon`/`toggle`/`status`/`pause`/`resume`/`clear` em sessão real e imprime a saída de `status` sem conteúdo.
- [ ] **Step 5: Rodar verificação final**: `cargo fmt --all -- --check`, `cargo clippy -p clip-core -p clip-backends -p clip-daemon --all-targets -- -D warnings`, `cargo test -p clip-core -p clip-backends -p clip-daemon`, `git status`, e commitar.
