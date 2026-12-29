# Plano de testes

Casos do RFC §10 (T01–T12), com onde cada um está coberto hoje e o que falta.

## Cobertura automatizada

Executar com `cargo test -p clip-core -p clip-backends -p clip-daemon -p clip-ui`.
Nenhum caso usa conteúdo real: tudo é fictício e em diretórios temporários.

| Caso | Procedimento | Cobertura atual |
| --- | --- | --- |
| T01 | Copiar texto com acentos, espaços, linhas, PNG e HTML isolado | `clip-core` (validação de tipos e limites; HTML não é um tipo suportado) |
| T02 | Sequência A, B, A, C com `max_recent = 2` e reinício | `db_tests.rs::rf02_t02_dedup_and_quota_keep_c_a_after_restart` → C, A |
| T03 | Fixar A, copiar D e E, desafixar A com limite 2 | `db_tests.rs` (retenção e cota) + `policy_tests.rs::default_selection_prefers_newest_recent_then_first_pinned` |
| T04 | Remover PNG e interromper após o commit, antes da limpeza | `db_tests.rs::t04_pending_delete_survives_crash_and_cleans_png_without_resurrection` |
| T05 | Selecionar item e receber seu eco | `daemon::session_tests::t05_own_echo_is_ignored_but_external_identical_copy_renews_recency` |
| T06 | Trocar de janela antes do envio automático | `session_tests::rf05_t06_focus_change_before_auto_paste_blocks_every_key` e `..._with_verified_target_sends_exactly_one_shortcut` |
| T07 | Editor e terminal reconhecido com destino confirmado | `session_tests::auto_mode_uses_terminal_binding_for_recognized_terminal` |
| T08 | Teclado, botões, `Esc` e perda de foco | `clip-ui::panel` (ação de linha, botões consomem o clique) + `layout` |
| T09 | Quatro cantos, escalas 100%/150%, desconectar tela | `layout.rs::compute_panel_position` (5 casos); falta sessão multi-monitor real |
| T10 | Pausar durante leitura e filtro com origem desconhecida | `session_tests::rf09_t10_pause_cancels_inflight_read_blocks_writes_and_resume_ignores_old_selection` + `policy_tests::unknown_source_policy_controls_capture` |
| T11 | Negar protocolo, disco cheio, PNG inválido | `db.rs` (limites, PNG inválido) + `ipc` (linha acima de 4 KiB, versão, op desconhecida) |
| T12 | Permissões e logs com texto marcador | `db.rs` (`0700`/`0600`); logs não gravam conteúdo por construção |

## Validação em sessão real executada (texto via `wlr-data-control`)

Em sessão Pop!_OS/COSMIC Wayland (`WAYLAND_DISPLAY=wayland-1`, compositor anunciando
`zwlr_data_control_manager_v1` e `ext_data_control_manager_v1`), com `XDG_DATA_HOME`/
`XDG_RUNTIME_DIR` isolados em `/tmp` e `WAYLAND_DISPLAY` absoluto para o socket real:

- Daemon subiu com backend vivo (`leitura=true publicar=true`, demais capacidades `false`).
- Cópias externas publicadas por um segundo cliente Wayland (ofertas `text/plain`) foram
  capturadas pelo daemon e listadas via IPC `list` em ordem de recência.
- `pause` bloqueou nova cópia durante a pausa; `resume` não importou retroativamente a
  seleção vigente e manteve a contagem em 2.
- IPC `activate` publicou o item de volta na seleção do compositor: `wl-paste -n` leu
  exatamente o texto esperado, e o eco próprio não gerou duplicata nem erro.
- Uma cópia externa posterior ao eco foi capturada normalmente (`último erro: nenhum`).

Roteiro manual de diagnóstico vivo: `cargo run -p wayland-cosmic --example live_probe`
(observa e lê ofertas por 6 s) ou `-- publish "texto"` (publica e observa o eco).

## Testes de sessão real (ainda pendentes)

Exigem Pop!_OS com COSMIC e não rodam em CI:

1. Captura e publicação de **PNG** no backend vivo (publicação de imagem ainda não ligada).
2. Abrir o painel com `Super+V`, navegar com ↑/↓, fixar com `Ctrl+P`, remover com
   `Delete` e fechar com `Esc` numa janela real visível (hoje o smoke só prova o spawn).
3. Confirmar que nenhuma ativação acidental ocorre ao clicar nos botões da linha.
4. Registrar versão do sistema, compositor, escala, monitores, protocolos
   autorizados e resultado por caso.
5. Testar os quatro cantos, escalas 100% e 150% e a desconexão de uma tela.

Roteiro parcial sem sessão gráfica: `scripts/session-smoke.sh` (daemon, `toggle`,
`status`, `pause`, `resume`, `clear` em diretórios temporários).

## Medição de abertura

Meta do RFC: `p95 < 50 ms` do acionamento do atalho ao primeiro quadro com conteúdo.

Protocolo previsto:

1. Daemon aquecido, 30 recentes e 5 fixados, incluindo PNG.
2. 100 aberturas consecutivas via `clipsticker toggle`, medindo do envio do IPC até o
   primeiro quadro apresentado.
3. Relatar mediana e p95; reportar separadamente partida fria e o tempo entre o
   recebimento do IPC e o desenho.
4. Se houver apenas medição interna, identificar a parcela não medida (aqui: do
   acionamento do atalho pelo desktop até o daemon).

**Status: não medido.** Nenhum número deve ser publicado antes dessas medições.

## Matriz de ambientes

| Ambiente | Sessão | Esperado |
| --- | --- | --- |
| Pop!_OS 24.04 / COSMIC | Wayland | Alvo prioritário: captura/publicação de texto vivas via `wlr-data-control`; colagem manual (`Ctrl+V`) |
| GNOME 46+ | Wayland | Sem `wlr-data-control`: cai no simulado nesta etapa (não captura) |
| COSMIC / X11 | X11 | Capacidades por extensão (XFixes, XQueryPointer, XTest) |
| Outros desktops Wayland | Wayland | Não certificado; capabilities podem ser ausentes |

Em qualquer ambiente sem capacidade de injeção, o ClipSticker deve apenas copiar.