# Diagnóstico

Tabela do RFC §09, com a verificação possível nesta versão.

| Sintoma | Verificação e ação |
| --- | --- |
| `Super+V` abre outro recurso | Teste `clipsticker toggle` no terminal. Se funcionar, o conflito é do atalho do desktop: reassociar em Configurações → Teclado |
| Painel abre mas nada novo aparece | `clipsticker status`: confira `pausado`, contagens e `último erro`. Com filtros de privacidade ativos, origem desconhecida pode bloquear toda captura (`privacy.unknown_source`). Copie um texto curto de teste |
| Painel aparece centralizado | Conferir capacidade de âncora no `status` (`âncora=`). O centro é o comportamento previsto quando não há coordenada confiável |
| Item fica copiado sem colar | Conferir `paste.mode` (o padrão `copy` não cola), autorização de injeção e foco verificado. Use o atalho do aplicativo de destino |
| Imagem some após reinício | Conferir o diretório de dados, o arquivo `images/<hash>.png` correspondente e o espaço em disco. O daemon reconcilia os arquivos na partida |
| Captura falha após troca de sessão | Reconectar ao compositor e repetir a sondagem de capacidades: reiniciar o daemon |

## Comandos de verificação

```sh
clipsticker status        # versão, capacidades, pausa, contagens, última classe de erro
clipsticker toggle        # isola o problema entre atalho do desktop e daemon
clipsticker pause         # suspende capturas sem perder o histórico
clipsticker resume        # retoma sem importar a seleção já presente
```

O `status` nunca imprime conteúdo, hash ou título de janela.

## Classes de erro

| Classe | Significado | Ação |
| --- | --- | --- |
| `StorageCorrupt` | Banco inconsistente | Backup do diretório e reinstalação da migração |
| `StorageSqlite` / `StorageIo` | Erro de banco ou disco | Verificar espaço e permissões (`0700`/`0600`) |
| `LimitExceeded` | Texto, PNG ou pixels acima do limite | Ajustar `[history]` em `config.toml` |
| `InvalidPng` | PNG inválido | O item é marcado indisponível e não é ativado |
| `UnsupportedMigration` | Esquema de versão não suportado | Atualizar o binário |
| `PermissionDenied` | Injeção de teclas não autorizada | Manter `paste.mode = "copy"` |
| `MissingResource` | Capacidade ausente na sessão | Ver capacidades no `status` |
| `ConnectionLost` | Perda de conexão com o compositor | Reiniciar o daemon |
| `PasteDenied` | Destino não verificado no momento da ativação | Reativar pelo painel; nenhuma tecla foi enviada |

## Configuração inválida

O daemon inicia **pausado** e nomeia a chave no `status` (por exemplo
`privacy.unknown_source`). Corrija a chave e reinicie: nenhuma restrição de
privacidade é ignorada silenciosamente.

## Limitações conhecidas desta versão

- **Se `status` mostra `leitura=false publicar=false`, o daemon caiu no simulado.**
  Isso acontece fora de Wayland, em compositores sem `zwlr_data_control_manager_v1`
  (como GNOME) ou quando o daemon foi iniciado com `XDG_RUNTIME_DIR`/`WAYLAND_DISPLAY`
  que não apontam para o socket real do compositor (o socket Wayland fica em
  `$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY`). Nesse modo ele atende CLI e IPC, mas não lê
  nem publica conteúdo; o arranque registra `backend simulado` no stderr.
- **Imagem publicada via painel falha com `MissingResource` nesta etapa.** A
  publicação viva de texto funciona em `wlr-data-control`, mas a publicação de PNG
  ainda não está ligada.
- O painel é binário separado: se `clipsticker-panel` não foi compilado com
  `--features gtk-panel` e copiado junto ao `clipsticker`, `toggle` muda o estado
  no daemon mas nenhuma janela aparece (defina `CLIPSTICKER_PANEL` se necessário).
- O posicionamento por âncora (caret/ponteiro) não está ligado à superfície: o painel
  usa ancoragem fixa do layer-shell.
- Não há medição de abertura: a meta de `p95 < 50 ms` está em
  [TEST-PLAN.md](TEST-PLAN.md).
- Excluir do histórico não limpa o clipboard atual nem backups de outros programas.