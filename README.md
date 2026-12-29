# ClipSticker

[![CI](https://github.com/melkyfb/ClipSticker/actions/workflows/ci.yml/badge.svg)](https://github.com/melkyfb/ClipSticker/actions/workflows/ci.yml)
[![Licença: GPL-3.0-or-later](https://img.shields.io/badge/licen%C3%A7a-GPL--3.0--or--later-blue.svg)](LICENSE)

Gerenciador de área de transferência local para Linux (RFC 001 · versão 0.1.0).
Guarda textos UTF-8 e imagens PNG copiados, abre um painel compacto com `Super+V` e
permite voltar ao que estava fazendo com `Enter`. Trechos frequentes podem ficar fixados.

**Plataforma prioritária:** Pop!_OS com COSMIC em Wayland.

## Estado honesto do projeto

MVP funcional do núcleo, daemon, CLI/IPC e painel, com limitações declaradas:

- **Sem instalador.** Instalação e atalho são manuais (ver [docs/INSTALL.md](docs/INSTALL.md)).
- **Colagem automática condicionada.** O modo padrão (`paste.mode = "copy"`) apenas copia.
  O modo `auto` exige capacidade de injeção autorizada **e** destino verificado vigente;
  sem isso nenhuma tecla é enviada.
- **Captura e publicação de texto vivas em Wayland com `wlr-data-control`.** Quando
  `WAYLAND_DISPLAY` aponta para um compositor que anuncia
  `zwlr_data_control_manager_v1` e `wl_seat` (caso do COSMIC), o daemon usa o
  backend vivo (`wayland_cosmic::live`): captura novas cópias de texto, filtra o eco
  das próprias ativações e publica o item escolhido de volta na seleção do sistema
  (cole com `Ctrl+V` ou `Ctrl+Shift+V`). Sem sessão Wayland ou sem esse protocolo,
  cai no adaptador **simulado** (capacidades `false` no `status`, aviso no arranque)
  e não captura nada.
- **Limitações do backend vivo.** Publicação de imagem PNG ainda não está ligada
  (ativar imagem devolve `MissingResource`); leitura de PNG ainda não é anunciada
  como prioridade. Só o clipboard padrão é observado (não a seleção primária do
  botão do meio). A origem do aplicativo não é informada pelo `wlr-data-control`:
  se `privacy.unknown_source` restringir origem desconhecida, as cópias podem ser
  descartadas por política e aparecem no `status`. A colagem automática por injeção
  de teclas (`paste`) continua **desligada** (`colar=false` no `status`): em `auto`
  sem injeção, o ClipSticker apenas publica na área de transferência. No GNOME
  (sem `wlr-data-control`) cai no simulado.
- **O painel é iniciado pelo daemon, mas sem atalho próprio.** `toggle` abre inicia o
  binário irmão `clipsticker-panel` (ou `CLIPSTICKER_PANEL`), que pede os resumos por
  `list` e ativa por `activate`/`pin`/`delete`. O atalho `Super+V` é do desktop.
- **Posicionamento adaptável não está ligado à superfície.** `compute_panel_position`
  está testado, mas a janela usa ancoração fixa do layer-shell; a âncora por caret/
  ponteiro depende da capacidade de âncora da sessão.
- **Sem medição de desempenho.** A meta de `p95 < 50 ms` na abertura está definida em
  [docs/TEST-PLAN.md](docs/TEST-PLAN.md) mas ainda não foi medida em sessão real.
- **A camada GTK4 não compila em qualquer máquina:** exige `libgtk-4-dev` e
  `libgtk4-layer-shell-dev` (feature `gtk-panel`). O núcleo, o daemon e os contratos
  compilam sem bibliotecas do sistema.
- **Sem apagamento forense.** Excluir do histórico não limpa o clipboard atual, backups
  nem cópias de outros gerenciadores.

## Arquitetura

| Crate | Responsabilidade |
| --- | --- |
| `crates/clip-core` | Tipos, validação, configuração, política, layout e repositório SQLite (sem toolkit) |
| `crates/clip-daemon` | Instância única, CLI, protocolo IPC, eventos, fila serializada, pausa e colagem |
| `crates/clip-ui` | Lógica do painel (testável sem GTK) e superfície GTK4/layer-shell sob a feature `gtk-panel` |
| `crates/clip-backends` | Contratos `ClipboardProvider`/`AnchorProvider`/`PasteInjector` e adaptador simulado |
| `crates/wayland-cosmic` | Backend vivo `wlr-data-control` (`live`) e classificação pura de capacidades |
| `crates/x11` | Classificação de capacidades X11 (XFixes, XQueryPointer, XTest) |

Toda mutação passa pela fila serializada do daemon. O painel nunca recebe conteúdo
integral: ele pede resumos (`list`) e ativa um item pelo ID (`activate`).

## Compilar e testar

```sh
# Núcleo, contratos e daemon: não exigem bibliotecas do sistema.
cargo test -p clip-core -p clip-backends -p clip-daemon -p clip-ui

# Painel GTK4 (requer libgtk-4-dev e libgtk4-layer-shell-dev).
cargo build -p clip-ui --features gtk-panel --bin clipsticker-panel
```

O workspace usa `default-members` para que `cargo test` sem `-p` não exija as devlibs
do GTK4/X11.

## CLI

| Comando | Resultado |
| --- | --- |
| `clipsticker daemon` | Inicia a instância única da sessão gráfica |
| `clipsticker toggle` | Abre ou fecha o painel; informa se o serviço estiver ausente |
| `clipsticker status` | Versão, capacidades, pausa, contagens e última classe de erro |
| `clipsticker pause` / `resume` | Suspende ou retoma capturas sem importar a seleção atual |
| `clipsticker clear` | Limpa recentes e preserva fixados |
| `clipsticker clear --all` | Exclui as duas seções após confirmação (`--yes` para não interativo) |

Códigos de saída: `0` sucesso, `1` falha operacional, `2` argumentos inválidos.
O cliente não imprime conteúdo da área de transferência.

## IPC

Uma mensagem JSON por linha em socket Unix em `$XDG_RUNTIME_DIR/clipsticker`, com
validação de usuário do par, versão `1`, limite de 4 KiB e recusa de conteúdo:

```json
{"v":1,"id":7,"op":"toggle"}
{"v":1,"id":7,"ok":true,"state":"open"}

{"v":1,"id":11,"op":"list"}
{"v":1,"id":11,"ok":true,"items":[{"id":1,"content_type":"text","preview":"duas linhas…","is_pinned":false,"use_seq":3,"available":true,"created_at":1,"last_used_at":1,"width":null,"height":null}]}

{"v":1,"id":12,"op":"activate","item":1}
{"v":1,"id":12,"ok":true,"state":"published"}

{"v":1,"id":13,"op":"pin","item":1}
{"v":1,"id":13,"ok":true,"state":"pinned"}

{"v":1,"id":14,"op":"delete","item":1}
{"v":1,"id":14,"ok":true,"state":"deleted"}
```

`list` devolve apenas resumos, truncados para caber no limite de 4 KiB; `activate`,
`pin` e `delete` levam um ID, nunca conteúdo. Uma resposta que não cabe no limite é
respondida com um JSON de erro, nunca com o socket fechado em silêncio.

## Atalho no COSMIC

O atalho é do desktop, não do aplicativo: crie um atalho personalizado executando
`clipsticker toggle` e associe `Super+V` (ou outra combinação livre). Detalhes em
[docs/INSTALL.md](docs/INSTALL.md).

## Configuração

`$XDG_CONFIG_HOME/clipsticker/config.toml`, validada de forma estrita: chave
desconhecida ou valor inválido faz o daemon **iniciar pausado** e nomear a chave no
`status`, em vez de ignorar a restrição. Exemplo em
[examples/clipsticker.toml](examples/clipsticker.toml) e apêndice no
[docs/migration.sql](docs/migration.sql) / [docs/config.example.toml](docs/config.example.toml).

## Privacidade

- Diretório de dados `0700`, arquivos `0600`; PNGs em `images/<sha256>.png`.
- Sem logs de conteúdo, hash ou título de janela; sem telemetria.
- `privacy.ignored_app_ids` bloqueia origens conhecidas; com filtros ativos, origem
  desconhecida segue `unknown_source` (`skip`, `skip_if_filtered`, `allow`). Nem o
  `wlr-data-control` nem o adaptador simulado reportam o aplicativo de origem, então
  o descarte por política aparece no `status` como `FilteredSource` ou
  `FilteredUnknownSource` — nunca em silêncio.
- Pausa persistente entre reinícios (marcador `paused` no diretório de dados, `0600`);
  retomar não captura a seleção já presente.

## Documentação

- [Changelog](CHANGELOG.md)
- [Instalação](docs/INSTALL.md) · [Diagnóstico](docs/TROUBLESHOOTING.md)
- [Plano de testes](docs/TEST-PLAN.md) · [Contribuição](docs/CONTRIBUTING.md) · [Segurança](docs/SECURITY.md)
- [Design aprovado](docs/superpowers/specs/2026-12-28-clipsticker-design.md) · [Plano de implementação](docs/superpowers/plans/2026-12-28-clipsticker.md)
- [Migração SQL](docs/migration.sql) · [Configuração de exemplo](docs/config.example.toml)

## Licença

GPL-3.0-or-later. Ver [LICENSE](LICENSE) e [LICENSE-NOTICE.md](LICENSE-NOTICE.md).