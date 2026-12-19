# Changelog

O que muda em cada versão do rats-claude (o binário `rtc`). Cada versão tem uma tag `vX.Y.Z` na
`main` e uma release no GitHub, com o binário para Linux. O AGENTS.md diz como lançar uma versão.

Todo PR com mudança visível para quem usa acrescenta uma linha em `## Não lançado`, com o número
do PR, na subseção do tipo dela, que decide o número da próxima versão:

- `### Mudanças incompatíveis`: o que quebra o jeito de usar de antes (uma tecla ou opção que
  some ou muda de sentido, um arquivo que o rtc deixa de ler). Sobe o X; enquanto o X é 0, sobe
  o Y, como no Cargo.
- `### Novidades`: o que acrescenta ou muda sem quebrar. Sobe o Y.
- `### Correções`: o que conserta o que já existia. Sobe o Z.

As subseções vão nessa ordem, e só aparecem as que têm item. Ao lançar, o
`scripts/lancar-versao.sh` calcula o número e dá à seção o número e a data da versão.

## Não lançado

## 0.1.0 — 17/12/2026

A primeira versão do rats-claude, feita a partir do RBC (`rbc` 0.2.0 com o que estava em
`Não lançado` na `develop` de 17/12/2026, commit `781227e`), agora dentro do ecossistema rats.

### Novidades

- O executável se chama `rtc`, e o pacote, `rats-claude`. Tudo o que o RBC fazia vem junto: as
  sessões do Claude Code em stream-json, a trava de cobrança, as contas, os environments, os
  worktrees, o terminal embutido, o diff, os diagramas Mermaid, as imagens e o modo janela.
- O tema padrão é o **rats Original**, lido da biblioteca `rats-theme`, com o realce de sintaxe
  Rust Gold. Os outros temas do RBC continuam no `F9` e no `--fosforo`.
- As pastas do rtc ficam nas do ecossistema: `~/.config/rats/claude/` (pela `rats-config`),
  `~/.local/state/rats/claude/` e `~/.cache/rats/claude/`. O rtc não lê nem muda as pastas do
  RBC, e os dois podem ficar instalados lado a lado.
- No modo janela (`--janela`), a fonte padrão é a oficial do rats, a Monaspice Xe Nerd Font Mono
  (`rats-assets`), quando está instalada. Sem ela, vale a fonte monoespaçada do sistema.
- As variáveis de ambiente passam a se chamar `RTC_CLI`, `RTC_FONTE`, `RTC_FONTE_PX`,
  `RTC_MMDC` e `RTC_CHROME`.
- O ícone e o atalho do menu (`scripts/instalar-atalho.sh`) usam as cores da identidade rats.
- A interface usa o Ratatui 0.30, o Crossterm 0.29 e o `ratatui-wgpu` 0.6 (wgpu 30), as mesmas
  versões das bibliotecas rats.
