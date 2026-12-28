# Segurança e privacidade

## Reportar uma vulnerabilidade

Use canal privado: abra uma **private vulnerability report** em
`https://github.com/melkyfb/ClipSticker/security/advisories/new` (aba Security →
Report a vulnerability). Não publique detalhes exploráveis em issues abertas enquanto
a correção não estiver disponível.

Inclua: versão ou commit, ambiente (distro, compositor, sessão), passos de
reprodução com conteúdo fictício e impacto esperado.

## Dados sensíveis no histórico

O histórico do ClipSticker pode conter senhas, tokens, documentos e imagens privadas.

- Armazenamento local **sem criptografia própria**. SHA-256 serve à deduplicação, não
  é proteção.
- Diretório de dados `0700`, arquivos `0600`, socket `0600` em `$XDG_RUNTIME_DIR`.
- Nenhum log de texto, hash de conteúdo, imagem ou título de janela. Sem telemetria.
- IPC valida o uid do par, a versão do protocolo e o limite de 4 KiB, e recusa
  campos desconhecidos — o protocolo de controle dispensa conteúdo.
- **Não há apagamento forense.** Excluir do histórico não limpa o clipboard atual,
  backups nem cópias de outros gerenciadores. Fixados não têm cota numérica.

## Superfícies de risco

| Superfície | Controle |
| --- | --- |
| Leitura da seleção | `privacy.ignored_app_ids` bloqueia origens conhecidas; `unknown_source` decide o resto (com filtros ativos o padrão pode bloquear toda captura) |
| Pausa | Pausa visível e persistente; retomar não captura a seleção já presente |
| Colagem automática | Só com capacidade autorizada **e** destino verificado vigente; troca de foco invalida o destino e nenhuma tecla é enviada |
| Arquivos PNG | Escrita atômica no mesmo diretório, limpeza restrita a nomes gerados em `images/`, symlinks rejeitados |
| Recuperação | `pending_delete` reprocessado na partida sem ressuscitar itens removidos |

## Conteúdo de teste

Use apenas conteúdo fictício em testes, documentos e relatórios de bug. Um relatório
com senha, token ou dado real deve ser tratado como vazamento: remova antes de enviar.