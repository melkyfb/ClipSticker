# Aviso de licença

## Escolha do mantenedor: GPL-3.0-or-later

O RFC 001 deixava a escolha entre MIT e GPL-3.0 ao mantenedor após a revisão das
dependências. Decisão registrada: **GNU General Public License, versão 3 ou
superior** (`GPL-3.0-or-later`), texto em [LICENSE](LICENSE).

Motivos que sustentam a escolha:

- As dependências do workspace são compatíveis com GPL-3.0: `rusqlite` (embutido,
  público domínio), `serde`, `serde_json`, `toml`, `sha2`, `clap`, `thiserror`,
  `libc`, `gtk4` e `gtk4-layer-shell` (LGPL-2.1 ou superior, compatível com
  distribuição GPL, ligados dinamicamente).
- As ligações Wayland usam `wayland-client`, `wayland-backend` e `wayland-scanner`
  (MIT), compatíveis com GPL-3.0.
- A cópia reciprocamente obrigatória é desejável para um gerenciador de área de
  transferência: forks que adicionem telemetria, sincronização ou captura de
  conteúdo sensível devem compartilhar as melhorias.
- O RFC proíbe telemetria por padrão e sincronização no MVP; a licença reforça essa
  direção em vez de permitir derivada proprietária.

## O que a licença não muda

- A política de privacidade do produto permanece a do RFC §08: armazenamento local
  sem criptografia própria, sem logs de conteúdo e sem telemetria. Licença e política
  são coisas distintas.
- Ausência de apagamento forense: nenhum termo de licença cria essa promessa.

## Arquivos de terceiros

- `docs/migration.sql` e `docs/config.example.toml` são cópias literais dos apêndices
  A e B do RFC 001 e seguem a mesma licença do projeto.
- `crates/wayland-cosmic/protocol/wlr-data-control-unstable-v1.xml` é cópia do XML
  de protocolo do **wlroots**, licença **MIT/X11** (permissiva e compatível com
  GPL-3.0). O texto de copyright original está preservado no bloco `<copyright>`
  do próprio arquivo e a origem upstream está documentada no comentário do cabeçalho.
  O código Rust correspondente é gerado em tempo de compilação por `wayland-scanner`.

## Mudança futura

A troca de licença exigiria confirmação de todos os contribuidores. Nenhuma
relicença está em vigor: enquanto este arquivo existir, GPL-3.0-or-later é a licença
do repositório.