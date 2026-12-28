# ClipSticker — Projeto aprovado (RFC 001 · 0.1.0)

## Intenção e motivo
Implementar o aplicativo descrito no RFC 001 anexado (`ClipSticker.pdf`, 14 páginas): um gerenciador de área de transferência local para Linux que guarda textos UTF-8 e imagens PNG copiados, oferece um painel compacto aberto por `Super+V` com seções **Fixados** e **Recentes**, e permite copiar com `Enter` voltando ao aplicativo de destino. Prioridade: Pop!_OS com COSMIC em Wayland. O RFC é a especificação de produto e engenharia; este documento registra as decisões de execução.

## Objetivos
- Workspace Rust com os 6 crates definidos no RFC: `clip-core`, `clip-daemon`, `clip-ui`, `clip-backends`, `wayland-cosmic`, `x11`.
- Persistência SQLite conforme Apêndice A (migração idempotente em banco vazio, `use_seq` monotônico, `pending_delete`, PNGs em `images/<sha256>.png`).
- Configuração TOML conforme Apêndice B, com validação estrita e fail-closed de privacidade.
- CLI + IPC JSON por linha em socket Unix em `XDG_RUNTIME_DIR/clipsticker`, com validação de usuário do par, versão e limite de 4 KiB.
- Painel GTK4 + `gtk4-layer-shell` com design system acessível, teclado completo, posicionamento adaptável e miniaturas fora da thread gráfica.
- Testes do núcleo (T01–T05, T08, T10, T11, privacidade e concorrência), harness de sessão simulada e documentação operacional completa (README, instalação, diagnóstico, contribuição, licença a escolher pelo mantenedor).
- Repositório Git pronto para publicação no GitHub.

## Não-objetivos (MVP)
HTML, sincronização, OCR, plugins dinâmicos, criptografia própria, telemetria, colagem automática não verificada, dispositivos virtuais de entrada (`ydotool`), suporte certificado a outros desktops.

## Anti-objetivos
Registrar conteúdo da área de transferência ou hashes/títulos de janela em logs; ignorar silenciosamente chaves inválidas de privacidade; prometer apagamento forense; repetir automaticamente uma colagem de resultado incerto.

## Restrições do ambiente de desenvolvimento
- Sem `cargo`/`rustc`, `pkg-config`, `gtk4-dev`, `gtk4-layer-shell-dev`, `sqlite3` CLI nem `sudo` na máquina de geração; há `gcc`, Python 3.14 com `sqlite3`, rede e sessão COSMIC/Wayland declarada.
- Rust é instalado em `~/.cargo`/`~/.rustup` (usuário, sem root) para compilar e testar `clip-core`, `clip-daemon` e `clip-backends` com `rusqlite` bundled.
- `clip-ui`, `wayland-cosmic` e `x11` dependem de bibliotecas de sistema (GTK4, layer-shell, X11/XFixes/XTest) ausentes aqui: o código é entregue completo e revisado estaticamente, com instruções reproduzíveis de build para uma máquina com as devlibs. O `Cargo.toml` usa `default-members` para permitir `cargo test --workspace` apenas onde as devlibs existirem, sem quebrar a verificação do núcleo.
- Sem conector GitHub configurado nesta sessão: o repositório é inicializado localmente e o push fica condicionado à conexão pelo usuário.

## Abordagens consideradas
1. **Workspace Rust completo + design system (aprovada)** — entrega o sistema real conforme o RFC, validando o que o ambiente permite e declarando a limitação de build da UI.
2. Protótipo visual HTML primeiro — descartada: não entrega daemon/captura e exigiria reimplementação em GTK4.
3. Apenas fundação executável sem painel — descartada: o usuário pediu "tudo completo".

## Decisões de execução
- **Política e toolkit separados**: `clip-core` não depende de GTK4, Wayland nem X11; toda mutação passa por uma fila serializada no daemon.
- **Adaptadores compilados** no workspace (sem ABI dinâmica), com `clip-backends` fornecendo um adaptador simulado determinístico para testes de sessão, permissão negada, desconexão e foco.
- **Design do painel**: tokens de cor/tipografia/espaçamento derivados do tema do sistema, largura-alvo 360 px, duas linhas máximo para prévia de texto, estados de foco visíveis, rótulos acessíveis, botões que consomem o clique, sem emoji como ícone (símbolos vetoriais/unicode tipográficos de estado com texto acessível). Derivado de `ui-ux-pro-max` e `ui-styling`, mantendo a estética compacta do diagrama do RFC.
- **Concorrência**: geração de seleção por leitura, cancelamento no pause, `OfferId` para ignorar o eco próprio, `VerifiedTarget` que expira na troca de foco, uma única tentativa de colagem.
- **Segurança de arquivos**: diretórios `0700`, arquivos `0600`, escrita atômica de PNG no mesmo diretório, limpeza restrita a nomes gerados em `images/` e rejeição de symlinks.
- **Licença**: não atribuída (RFC deixa a escolha entre MIT e GPL-3.0 ao mantenedor); `LICENSE` permanece como decisão pendente documentada.

## Deixado ao implementador
Nomes de tipos internos, organização de módulos, mensagens internas de canal, detalhes de layout CSS/GTK e redação dos testes unitários, desde que respeitem os contratos e critérios RF01–RF09 e T01–T12 do RFC.
