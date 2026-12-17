# 0001 — O rats-claude parte do código do RBC

Data: 17/12/2026 · Estado: tomada na implementação inicial, sem aprovação explícita da pessoa
(a pessoa pediu "baseado no RBC, com as devidas alterações"; os pontos abaixo são as alterações
escolhidas e ficam abertos para revisão).

## Contexto

O RBC é uma TUI completa para o Claude Code (cerca de 34 mil linhas, 387 testes). As bibliotecas
rats estão na base 0.1.0: tema, configuração, recursos, contratos, entrada, runtime e backends
mínimos.

## Decisões

1. **Portar o RBC inteiro e renomear**, em vez de reescrever sobre as bibliotecas: pacote
   `rats-claude`, lib `rats_claude`, binário `rtc`, variáveis `RTC_*`. Mantém tudo o que o RBC faz
   e os testes dele.
2. **Ratatui 0.30, Crossterm 0.29 e ratatui-wgpu 0.6** (wgpu 30), as versões das bibliotecas
   rats, para os tipos (`Color`, `Style`) serem os mesmos dos crates rats.
3. **Tema padrão rats Original pela `rats-theme`**, sem copiar as cores. Mapeamento dos papéis
   no módulo `tema::rats`; os papéis sem equivalente no `[ui]` do tema (markdown, andamento,
   matizes) são proposta do rtc.
4. **Pastas no padrão do ecossistema**: `~/.config/rats/claude/` (pela `rats-config`),
   `~/.local/state/rats/claude/` e `~/.cache/rats/claude/`. Sem migração do RBC nem do
   beck-claude: os apps convivem sem mexer um no outro.
5. **Fonte oficial na janela**: a Monaspice Xe Nerd Font Mono (`rats-assets`) vem antes da fonte
   do sistema, quando instalada; o `RTC_FONTE` continua vencendo.
6. **Dependências rats por git** (`branch = "main"`), para o repositório compilar sozinho.
7. **Versão 0.1.0**, tag `v0.1.0`, com o processo de versões do RBC (`scripts/lancar-versao.sh`).

## Pendências

- Ciclo de eventos em `rats-runtime`/`rats-terminal`/`rats-input`/`rats-wgpu`: exige evoluir as
  bibliotecas (runtime assíncrono ou ponte Tokio, estados de tecla, pós-processador de imagens
  no backend wgpu).
- Os temas externos da `rats-theme` são só prévias de 5 cores; o rtc mantém as paletas completas
  dele. Levar essas paletas para a `rats-theme` evitaria a duplicação.
- O mapeamento ANSI de 16 cores do rats Original não está definido no tema oficial; o rtc usa os
  matizes acima.
