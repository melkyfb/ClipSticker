# Contribuição

## Fluxo

1. Abra uma discussão descrevendo ambiente, protocolos e permissões necessárias —
   obrigatório para propor ou alterar um backend.
2. Crie um branch a partir de `main` e trabalhe com testes em cada passo
   (ver [TEST-PLAN.md](TEST-PLAN.md) para os casos T01–T12).
3. Abra um pull request com o que foi verificado e o que não foi.

## Regras do núcleo

- `clip-core` não depende de GTK4, Wayland nem X11. Toda mutação passa pela fila
  serializada do daemon.
- Nenhuma condição de plataforma entra no núcleo: capacidades são declaradas pelos
  adaptadores e consumidas pelo daemon.
- O protocolo de controle não transporta conteúdo. Novas operações levam IDs e
  resumos, nunca textos, hashes ou imagens.
- Falha é fail-closed: capacidade ausente vira erro explicado, não comportamento
  silencioso. Configuração inválida inicia pausada nomeando a chave.

## Propor um backend

1. Implementar `ClipboardProvider`, `AnchorProvider` e `PasteInjector` (ou um
   `BackendSet` que os una) em um crate próprio do workspace.
2. Declarar **apenas** as capacidades comprovadas em `capabilities()`. Classificação
   de capacidades deve ser uma função pura e testável, como
   `wayland_cosmic::probe_capabilities` e `x11_backend::probe_capabilities`.
3. Incluir testes de negativa de permissão, recurso ausente, desconexão e reconexão
   que reavalie capacidades.
4. Não reivindicar colagem automática sem destino verificado; o modo `auto` só é
   liberado nos ambientes aprovados em T06 e T07.

## Verificação local

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p clip-core -p clip-backends -p clip-daemon -p clip-ui

# Camada GTK4 (requer libgtk-4-dev e libgtk4-layer-shell-dev).
cargo clippy -p clip-ui --features gtk-panel --all-targets -- -D warnings
```

### Compilar a camada GTK sem root

Em máquinas sem `sudo` e sem as devlibs instaladas, dá para montar um sysroot local a
partir dos `.deb` e usar `pkg-config` dele:

```sh
mkdir -p ~/debs ~/sysroot && cd ~/debs
apt-get --print-uris -y install pkgconf libgtk-4-dev libgtk4-layer-shell-dev \
  | grep -o "^'[^']*'" | tr -d "'" | xargs -P 8 -n 1 curl -fsSO
for f in *.deb; do dpkg-deb -x "$f" ~/sysroot; done
# As devlibs trazem symlinks para libs de runtime já presentes no sistema.
cd ~/sysroot/usr/lib/x86_64-linux-gnu
for l in gtk-4 pango-1.0 pangocairo-1.0 harfbuzz gdk_pixbuf-2.0 cairo cairo-gobject \
         graphene-1.0 gio-2.0 gobject-2.0 glib-2.0 vulkan; do
  tgt=$(ls /usr/lib/x86_64-linux-gnu/lib$l.so.* | head -1) && ln -sf "$tgt" "lib$l.so"
done

export PATH="$HOME/sysroot/usr/bin:$PATH"
export PKG_CONFIG_PATH="$HOME/sysroot/usr/lib/x86_64-linux-gnu/pkgconfig"
export LIBRARY_PATH="$HOME/sysroot/usr/lib/x86_64-linux-gnu"
export LD_LIBRARY_PATH="$HOME/sysroot/usr/lib/x86_64-linux-gnu"
cargo clippy -p clip-ui --features gtk-panel --all-targets -- -D warnings
```

Isso valida compilação e link; não substitui um teste de sessão real com compositor.

`cargo test --workspace` passa a incluir `clip-ui`, `wayland-cosmic` e `x11`; apenas a
feature `gtk-panel` exige as devlibs. O workspace mantém `default-members` sem
`clip-ui` para que `cargo test` sem `-p` funcione em máquinas sem GTK.

## Estilo

- Comentários e documentação em português; nomes de código em inglês.
- Sem emoji como ícone: estado é forma **e** texto, com rótulo acessível.
- Sem registrar conteúdo, hash ou título de janela em logs, em testes ou em fixtures.
- Testes com conteúdo fictício apenas.

## Licença

Ao contribuir você concorda que o código entra sob GPL-3.0-or-later.