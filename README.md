# ClipSticker

Gerenciador de área de transferência local para Linux (RFC 001 · versão alvo 0.1.0).
Guarda textos UTF-8 e imagens PNG copiados, abre um painel compacto com `Super+V` e
permite voltar ao que estava fazendo com `Enter`. Trechos frequentes podem ficar fixados.

**Plataforma prioritária:** Pop!_OS com COSMIC em Wayland.

## Estado do projeto

Em implementação a partir da RFC 001. Ainda não há aplicativo instalável, medições de
desempenho nem compatibilidade certificada em outros desktops. A colagem automática é
condicionada às capacidades verificadas da sessão; o modo padrão apenas copia.

## Arquitetura

| Crate | Responsabilidade |
| --- | --- |
| `crates/clip-core` | Tipos, validação, ordenação, retenção, configuração e repositório SQLite |
| `crates/clip-daemon` | Instância única, CLI, eventos, ciclo de vida, política de colagem e fila de escrita |
| `crates/clip-ui` | GTK4, acessibilidade, miniaturas, seleção por ID e desenho da superfície |
| `crates/clip-backends` | Contratos comuns, capacidades e adaptador simulado para testes |
| `crates/wayland-cosmic` | Integração inicial com seleção Wayland e superfície via `gtk4-layer-shell` |
| `crates/x11` | Futura integração XFixes, XQueryPointer e XTest |

## Documentação

- [Design aprovado](docs/superpowers/specs/2026-12-28-clipsticker-design.md)
- [Plano de implementação](docs/superpowers/plans/2026-12-28-clipsticker.md)
- [Migração SQL](docs/migration.sql) · [Configuração de exemplo](docs/config.example.toml)
- [Instalação](docs/INSTALL.md) · [Diagnóstico](docs/TROUBLESHOOTING.md) · [Testes](docs/TEST-PLAN.md) · [Contribuição](docs/CONTRIBUTING.md)

## Licença

Ainda não definida: RFC 001 deixa a escolha entre MIT e GPL-3.0 ao mantenedor após
revisão das dependências. Ver `LICENSE-NOTICE.md`.
