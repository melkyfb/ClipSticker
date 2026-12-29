# Instalação

ClipSticker 0.1.0 é um MVP sem instalador: compila-se do código e o atalho é
configurado no desktop.

## Dependências

Sempre necessárias:

```sh
sudo apt install build-essential pkg-config
```

Apenas para o painel GTK4 (`clipsticker-panel`):

```sh
sudo apt install libgtk-4-dev libgtk4-layer-shell-dev
```

Rust 1.85 ou superior (o repositório fixa a toolchain em `rust-toolchain.toml`):

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

O `clip-core`, o `clip-daemon` e os contratos de backend compilam sem as bibliotecas
do sistema (`rusqlite` vem embutido).

## Compilar

```sh
cargo build --release                       # núcleo, daemon e CLI
cargo build --release -p clip-ui --features gtk-panel --bin clipsticker-panel
```

Binários em `target/release/`. O workspace usa `default-members`, então
`cargo build`/`cargo test` sem `-p` não exigem as devlibs do GTK4.

## Executar

```sh
cargo build --release -p clip-ui --features gtk-panel --bin clipsticker-panel
./target/release/clipsticker daemon      # instância única da sessão
./target/release/clipsticker status      # versão, capacidades, pausa e contagens
```

Compile o painel **antes** de subir o daemon: o `toggle` abre inicia o binário irmão
`clipsticker-panel` quando ele existe (ou o definido em `CLIPSTICKER_PANEL`). Sem o
binário, o toggle muda o estado do daemon e nada é exibido.

> Em sessão Wayland com `wlr-data-control` (como o COSMIC), o daemon captura e publica
> **texto** de forma viva (`status` mostra `leitura=true publicar=true`). Fora desse
> caso ele cai no adaptador **simulado** (capacidades `false`) e não captura conteúdo.
> Ativar um item copia seu texto para a seleção do sistema; cole com `Ctrl+V` (ou
> `Ctrl+Shift+V` no terminal), pois a injeção automática de teclas ainda não está ligada.
> Para usar o painel GTK4, compile `clipsticker-panel` com `--features gtk-panel` e
> deixe-o no mesmo diretório do `clipsticker` (ou aponte `CLIPSTICKER_PANEL`).

O socket fica em `$XDG_RUNTIME_DIR/clipsticker` (diretório `0700`, socket `0600`) e o
histórico em `$XDG_DATA_HOME/clipsticker` (padrão `~/.local/share/clipsticker`).

## Atalho `Super+V` no COSMIC

O atalho pertence ao desktop, não ao aplicativo:

1. Abra **Configurações → Teclado → Atalhos personalizados → Atalho personalizado**.
2. Nome: `ClipSticker`. Comando: caminho absoluto do binário, por exemplo
   `/home/voce/ClipSticker/target/release/clipsticker toggle`.
3. Associe `Super+V`. Se o COSMIC já usar essa combinação, o atalho do sistema abre
   outro recurso: teste `clipsticker toggle` no terminal e resolva o conflito.

Para o painel em si, o daemon precisa de uma sessão Wayland com layer-shell. Sem a
capacidade, o painel cai para o comportamento centralizado previsto no RFC.

## Verificação com conteúdo fictício

Use apenas texto de exemplo — nunca senhas, tokens ou dados reais:

```sh
./scripts/session-smoke.sh
```

O roteiro sobe o daemon em diretórios temporários, exercita `toggle`/`status`/`pause`/
`resume`/`clear`, imprime o `status` (sem conteúdo) e remove os diretórios ao final.

## Configuração

Copie o exemplo e edite:

```sh
mkdir -p ~/.config/clipsticker
cp examples/clipsticker.toml ~/.config/clipsticker/config.toml
```

Chave desconhecida ou valor inválido faz o daemon iniciar **pausado** e nomear a chave
em `clipsticker status`. Ajuste a chave indicada e reinicie o daemon.

## Backup e restauração

O histórico pode conter dados sensíveis. Trate a cópia como tal.

```sh
clipsticker pause                                    # ou encerre o daemon
cp -a ~/.local/share/clipsticker ~/backup-clipsticker
```

Restaurar com o serviço parado: preserve o diretório anterior, copie o backup de
volta, verifique a integridade do banco e confira as imagens em `images/` antes de
retomar a captura. O daemon processa a fila `pending_delete` na partida e não
ressuscita itens removidos.

## Desinstalar

Encerre o daemon, remova o atalho personalizado do desktop e apague
`~/.config/clipsticker` e `~/.local/share/clipsticker`. A exclusão do diretório de
dados remove histórico e imagens deste diretório; não afeta o clipboard atual nem
backups feitos por outros programas.