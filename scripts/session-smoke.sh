#!/usr/bin/env bash
# Fumaça de sessão do ClipSticker: daemon, toggle, status, pause, resume e clear.
#
# Usa apenas diretórios temporários e conteúdo fictício; remove tudo ao final.
# Não imprime conteúdo da área de transferência.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${CLIPSTICKER_BIN:-$ROOT/target/debug/clipsticker}"

if [[ ! -x "$BIN" ]]; then
  echo "binário ausente: $BIN" >&2
  echo "compile com: cargo build -p clip-daemon" >&2
  exit 2
fi

WORK="$(mktemp -d "${TMPDIR:-/tmp}/clipsticker-smoke-XXXXXX")"
cleanup() {
  if [[ -n "${PID:-}" ]] && kill -0 "$PID" 2>/dev/null; then
    kill "$PID" 2>/dev/null || true
    wait "$PID" 2>/dev/null || true
  fi
  rm -rf "$WORK"
}
trap cleanup EXIT

export XDG_RUNTIME_DIR="$WORK/runtime"
export XDG_DATA_HOME="$WORK/data"
export XDG_CONFIG_HOME="$WORK/config"
mkdir -p "$XDG_RUNTIME_DIR" "$XDG_DATA_HOME" "$XDG_CONFIG_HOME"
chmod 700 "$XDG_RUNTIME_DIR" "$XDG_DATA_HOME"

# O toggle inicia o painel como processo separado. Em um teste de fumaça não
# queremos uma janela solta na sessão: apontamos o painel para um marcador e
# verificamos que o daemon de fato o iniciou.
MARKER="$WORK/painel-iniciado"
export CLIPSTICKER_PANEL="/usr/bin/touch $MARKER"

echo "→ iniciando daemon em $XDG_DATA_HOME"
"$BIN" daemon >"$WORK/daemon.log" 2>&1 &
PID=$!

for _ in $(seq 1 60); do
  [[ -S "$XDG_RUNTIME_DIR/clipsticker" ]] && break
  sleep 0.05
done

if [[ ! -S "$XDG_RUNTIME_DIR/clipsticker" ]]; then
  echo "✗ daemon não criou o socket" >&2
  cat "$WORK/daemon.log" >&2
  exit 1
fi

run() {
  echo "→ clipsticker $*"
  "$BIN" "$@"
}

run status
run toggle
for _ in $(seq 1 40); do
  [[ -e "$MARKER" ]] && break
  sleep 0.05
done
if [[ -e "$MARKER" ]]; then
  echo "→ o daemon iniciou o painel (marcador criado)"
else
  echo "✗ toggle aberto não iniciou o painel" >&2
  cat "$WORK/daemon.log" >&2
  exit 1
fi
run status
run pause
run status
run resume
run clear
run status

echo
echo "→ permissões"
stat -c '%a %n' "$XDG_RUNTIME_DIR/clipsticker" \
  "$XDG_DATA_HOME/clipsticker" \
  "$XDG_DATA_HOME/clipsticker/history.db" 2>/dev/null || true

echo
echo "✓ fumaça de sessão concluída (sem conteúdo impresso)"