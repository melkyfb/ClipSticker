# Changelog

Todas as mudanças relevantes deste projeto são documentadas aqui.
O formato segue [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/) e o
projeto adere ao [versionamento semântico](https://semver.org/lang/pt-BR/).

## [Não publicado]

### Adicionado

- **`wayland-cosmic` (`live`)**: backend Wayland vivo via `zwlr_data_control_manager_v1`
  (`wlr-data-control-unstable-v1`, XML vendorado com licença MIT/X11 e origem):
  captura de novas ofertas de texto lidas por pipe, publicação de texto com anúncio de
  `text/plain` e `text/plain;charset=utf-8`, filtro de eco da seleção publicada por nós,
  leitura com limite de 16 MiB e prazo máximo de 3 s e handshake síncrono. Validado
  em sessão real COSMIC/Wayland contra cópias externas, `pause`/`resume` e `activate`
  (verificado com `wl-paste`). Exemplo de diagnóstico:
  `cargo run -p wayland-cosmic --example live_probe -- [publish texto]`.
- **`clip-daemon`**: seleciona o backend vivo quando `WAYLAND_DISPLAY` existe e o
  handshake `wlr-data-control`/`wl_seat` conclui; sem eles, mantém fallback honesto
  para o adaptador simulado (capacidades `false`). O worker separa a geração da
  oferta do backend da época de pausa/retomada do motor (`epoch`), de modo que
  leituras em voo de antes da pausa são descartadas sem bloquear cópias posteriores.

### Limitações conhecidas desta etapa

- Publicação de imagem PNG ainda não está ligada no backend vivo (retorna
  `MissingResource`); captura é priorizada para texto.
- Injeção de teclas (`paste`) e âncora por caret continuam desligadas
  (`colar=false`, `âncora=false`); ativação publica o texto na área de transferência.
- No GNOME (sem `wlr-data-control`) o daemon cai no adaptador simulado.

## [0.1.0] — 2026-12-28

Primeiro marco a partir do RFC 001. Entrega o núcleo, o daemon, o CLI/IPC, o painel e
os contratos de plataforma, com as limitações declaradas abaixo.

### Adicionado

- **`clip-core`**: tipos de domínio, hash canônico SHA-256 (`tipo || 0x00 || bytes`),
  validação estrita de `config.toml` (Apêndice B), política de captura e de navegação,
  posicionamento adaptável do painel e repositório SQLite conforme o Apêndice A —
  migração idempotente, `use_seq` monotônico, deduplicação por hash, cota de recentes,
  `pending_delete`, reconciliação de arquivos e permissões `0700`/`0600`.
- **`clip-backends`**: contratos `ClipboardProvider`, `AnchorProvider`,
  `PasteInjector` e `BackendSet`, com `MockBackend` determinístico para testes de eco,
  permissão negada, desconexão, oferta inválida e porta de publicação.
- **`clip-daemon`**: instância única por sessão, CLI (`daemon`, `toggle`, `status`,
  `pause`, `resume`, `clear`, `clear --all`), protocolo IPC JSON por linha em socket
  Unix com validação de uid do par, versão `1` e limite de 4 KiB, motor com fila
  serializada, geração por leitura, filtro de eco próprio, pausa com cancelamento de
  leitura em voo, `VerifiedTarget` expirável e uma única tentativa de colagem.
- **`clip-ui`**: lógica do painel testável sem toolkit (seleção estável por ID, prévia
  de duas linhas, ações de linha em que os botões consomem o clique, estados vazio e de
  erro separados) e superfície GTK4 + `gtk4-layer-shell` sob a feature `gtk-panel`, com
  tokens do design system, foco visível ≥ 2 px, estado de fixação por forma e texto,
  miniaturas validadas fora da thread gráfica e atalhos `Esc`/↑/↓/`Enter`/`Ctrl+P`/`Delete`.
- **`wayland-cosmic`** e **`x11`**: classificação pura de capacidades — interface
  anunciada sem autorização não é capacidade ativa, e reconexão reavalia.
- Protocolo IPC com `list`, `activate`, `pin` e `delete`: o painel nunca recebe
  conteúdo integral, apenas resumos truncados para caber no limite de 4 KiB.
- `scripts/session-smoke.sh`: fumaça de daemon/CLI em diretórios temporários, com
  verificação de permissões e de que o `toggle` inicia o painel.
- Documentação: README, instalação, diagnóstico (RFC §09), plano de testes (T01–T12),
  contribuição, segurança e aviso de licença.

### Corrigido

- Resposta `list` acima de 4 KiB era descartada em silêncio; agora o socket sempre
  recebe um JSON válido e a lista é dimensionada para caber no orçamento.
- Fixar e remover pelo painel eram apenas locais; viraram mutações do repositório.
- A pausa não sobrevivia ao reinício, contra o RFC §08; agora persiste em marcador
  `0600` no diretório de dados.
- Descarte por política de privacidade era silencioso; `status` passa a expor
  `FilteredSource` e `FilteredUnknownSource`.
- Miniaturas apontavam para um caminho inexistente; `ItemSummary` carrega o caminho
  real gravado pelo repositório.
- `list` lia o PNG inteiro apenas para obter dimensões; agora lê só o cabeçalho.

### Limitações conhecidas

- O daemon publicado roda com o adaptador **simulado**: atende CLI e IPC, mas não
  captura nem publica conteúdo. A ligação viva com `ext-data-control` exige sessão
  real com compositor.
- O posicionamento por âncora (caret/ponteiro) não está ligado à superfície: o painel
  usa ancoragem fixa do layer-shell.
- A camada GTK4 compila apenas com `libgtk-4-dev` e `libgtk4-layer-shell-dev`.
- A meta de abertura `p95 < 50 ms` não foi medida; o protocolo está em
  `docs/TEST-PLAN.md`.
- Não há instalador, nem apagamento forense, nem suporte certificado a outros desktops.

### Licença

GPL-3.0-or-later.

[Unreleased]: https://github.com/melkyfb/ClipSticker/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/melkyfb/ClipSticker/releases/tag/v0.1.0