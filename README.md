# ClipSticker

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
- **Adaptadores de plataforma são fail-closed.** `wayland-cosmic` e `x11` classificam
  capacidades a partir do que a sessão anuncia e autoriza, e recusam operações sem
  capacidade. A ligação viva com `ext-data-control`/XTest exige uma sessão real com
  compositor; até lá o daemon roda com o adaptador simulado determinístico.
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
| `crates/wayland-cosmic` | Classificação de capacidades Wayland/COSMIC (data-control, layer-shell) |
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
```

`list` devolve apenas resumos; `activate` leva um ID, nunca conteúdo.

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
  desconhecida segue `unknown_source` (`skip`, `skip_if_filtered`, `allow`).
- Pausa visível e persistente; retomar não captura a seleção já presente.

## Documentação

- [Instalação](docs/INSTALL.md) · [Diagnóstico](docs/TROUBLESHOOTING.md)
- [Plano de testes](docs/TEST-PLAN.md) · [Contribuição](docs/CONTRIBUTING.md) · [Segurança](docs/SECURITY.md)
- [Design aprovado](docs/superpowers/specs/2026-12-28-clipsticker-design.md) · [Plano de implementação](docs/superpowers/plans/2026-12-28-clipsticker.md)
- [Migração SQL](docs/migration.sql) · [Configuração de exemplo](docs/config.example.toml)

## Licença

GPL-3.0-or-later. Ver [LICENSE](LICENSE) e [LICENSE-NOTICE.md](LICENSE-NOTICE.md).