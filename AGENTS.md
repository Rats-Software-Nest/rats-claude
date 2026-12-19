# rats-claude (`rtc`)

Interface para o Claude feita em Rust com Ratatui, sobre o Claude Code, parte do ecossistema
**rats** (Rust App TUI). O pacote se chama `rats-claude`, a lib `rats_claude` e o binário e o
atalho do menu `rtc`. O app nasceu do RBC (`rbc` 0.2.0 + `develop` de 17/12/2026) e a 0.1.0 é a
primeira versão com este nome. O README explica as telas, as teclas e a trava de cobrança, e é a
referência do que o app faz.

Antes de começar, leia também o `AGENTS.md` do ecossistema, em `/home/jpbeckner/rats/AGENTS.md`
(na máquina da pessoa), que vale para todos os projetos rats.

## Ecossistema rats

- O repositório é `Rats-Software-Nest/rats-claude`. No checkout integrado, ele fica em
  `software/projetos/rats-claude/`, e as bibliotecas em `software/bibliotecas/`.
- As bibliotecas rats entram como dependências git (`branch = "main"`) no `Cargo.toml`, para o
  projeto compilar sozinho, fora do checkout integrado. Para testar uma mudança numa biblioteca
  antes do merge dela, use um `[patch."https://github.com/Rats-Software-Nest/<lib>"]` local, sem
  commitar o patch.
- Hoje o rtc usa a `rats-theme` (o tema padrão rats Original, em `src/tema.rs`, módulo `rats`), a
  `rats-config` (a pasta `~/.config/rats/`, em `src/locais.rs`), a `rats-assets` (a fonte oficial
  do modo janela, em `src/janela.rs`) e a `rats-core` (o `rats_claude::APP`). Funcionalidade que
  servir a outras aplicações vai para a biblioteca certa, e não fica duplicada aqui.
- O que ainda não usa as bibliotecas: o ciclo de eventos. O rtc roda num Tokio com o
  `EventStream` do Crossterm (`src/main.rs`) e no loop próprio do winit (`src/janela.rs`), e o
  `App` trata os `KeyEvent`/`MouseEvent` do Crossterm. A `rats-runtime` é síncrona (fila
  `sync_channel` e `View::draw(&self)`), a `rats-input` não tem os estados de tecla e as teclas de
  mídia que o app usa, e a `rats-wgpu` não tem o pós-processador das imagens. A troca para elas é
  uma pendência, que depende de evoluir essas bibliotecas antes.
- A identidade visual: o tema rats Original vem da `rats-theme`, sem cópia das cores aqui; a
  ferrugem (`brand_accent`) fica em elementos gráficos (marcadores, ícone), e não em texto
  pequeno; a fonte da janela é a Monaspice Xe Nerd Font Mono quando instalada.
- Os prompts de implementação ficam em `prompts/`.
- As compilações usam pelo menos cinco jobs (`.cargo/config.toml`).

## Como o app fala com o Claude

Não existe Agent SDK em Rust. O `src/agente.rs` abre o processo do `claude` com
`--input-format stream-json --output-format stream-json` e fala com ele pelo mesmo protocolo que
os SDKs usam por dentro: uma mensagem JSON por linha, e o canal de controle
(`control_request`/`control_response`) para permissões, modelo, esforço, interrupção e o resto.
A variável `RTC_CLI` troca o executável do `claude`.

## Onde fica cada coisa

- `src/lib.rs` e os módulos dele: a lógica sem interface, testável sem terminal e sem rede. O que
  der para separar da tela vai para cá.
- `src/agente.rs`: o processo do `claude`, o protocolo e as camadas 2 e 3 da trava de cobrança.
- `src/cobranca.rs`: as regras das três camadas da trava. A camada 1 (a conta, antes da primeira
  mensagem) é aplicada em `src/app/mod.rs`.
- `src/app/`: o estado do app (`mod.rs`), teclado e mouse (`teclas.rs`), a tela (`desenho.rs`), a
  conversa e os cartões (`conversa.rs`), o markdown (`markdown.rs`), o campo de texto
  (`editor.rs`) e a medida de texto em colunas (`texto.rs`).
- `src/contas.rs` e `src/app/contas.rs`: as contas e a tela que abre junto com o rtc. A global é
  o Claude Code da máquina (o `~/.claude`, sem `CLAUDE_CONFIG_DIR`); cada outra tem a pasta dela
  em `~/.config/rats/claude/contas/<nome>/`, que vai como `CLAUDE_CONFIG_DIR` ao `claude` e ao terminal
  embutido. As pastas de tudo o que é da conta ficam no `Config` (`Config::aplicar_conta`), e o
  código lê dali, nunca de um caminho fixo: nada de uma conta pode aparecer em outra.
- `src/environments.rs`: os environments do app do Claude e os criados no rtc, que dão nome e
  cor ao grupo do projeto na lista. Os do app também dão o modelo, o esforço e as pastas extras
  das sessões do projeto (aplicados em `src/app/mod.rs`), sem o worktree e sem o modo rápido.
  A caixa que cria e o `E` que apaga os do rtc ficam em `src/app/environment_novo.rs`.
- `src/janela.rs`: o modo janela (`--janela`), só compilado com a feature `janela`. Ele converte
  os eventos do winit nos `KeyEvent`/`MouseEvent` do crossterm, e por isso o app não sabe em que
  modo roda. A exceção é uma capacidade, e não o nome do modo: o `App::celula_px` (o tamanho da
  célula em pixels) só existe onde a tela desenha imagens, e só com ele a conversa reserva espaço
  para elas.
- `src/imagens.rs`, `src/app/imagem.rs` e `src/janela_imagens.rs`: as imagens da conversa. A
  conversa continua sendo linhas de texto; uma imagem reserva um retângulo de células em branco
  marcadas com o `HIDDEN` (que nenhum outro desenho usa) e vai para o `Quadro`, que o
  pós-processador da janela lê para colar os pixels por cima. O que for desenhado por cima de
  uma imagem apaga a marca, e a imagem some dessas linhas. Os testes do pós-processador rodam na
  GPU sem janela, e passam sem fazer nada numa máquina sem GPU.
- `src/memoria.rs`: o `malloc_trim`, que devolve ao sistema a memória que as leituras de
  histórico deixam nas arenas do malloc. A sessão parada há 30 minutos perde o processo do
  `claude` (`hibernar_paradas`, em `src/app/mod.rs`) e retoma na próxima mensagem.
- `src/temas.rs` e `src/app/seletor_temas.rs`: os temas que o seletor do `F9` oferece (os do
  rtc, de `src/tema.rs`, e os arquivos da pessoa em `~/.config/rats/claude/temas/`) e o seletor, que
  veste a tela com o tema em destaque como prévia. O app guarda o tema em uso no `App::paleta` e
  no `App::matizes`, e não pelo nome: o de um arquivo não está no código.
- `src/mermaid.rs` e `src/app/diagramas.rs`: os blocos `mermaid`, desenhados pelo `mmdc` em
  segundo plano. `src/realce.rs`: o realce de sintaxe, em papéis que a paleta pinta.
- `scripts/instalar-atalho.sh` e `desktop/rtc.desktop`: o atalho do menu do GNOME.
- `CHANGELOG.md`, `scripts/lancar-versao.sh` e `tests/changelog.rs`: as versões e as releases
  (veja `## Versões e releases`).

## Cores

O tema padrão é o rats Original (`rats-original`), lido da `rats-theme` em tempo de execução. As
paletas ficam em `src/tema.rs`, e a primeira de `ORDEM_FOSFORO` (`rats-original`) é a padrão. O
mapeamento dos papéis do rtc para os papéis do tema está no módulo `rats` e no README; os papéis
sem equivalente no `[ui]` do tema são uma proposta do rtc. Cor nova no rats Original vem da
`[palette]` oficial, e o teste `rats_original_so_com_as_cores_oficiais` confere. Os outros temas
(`dracula`, `gruvbox`,
`everforest`, `catppuccin`, `kanagawa`, `osaka`, `nightfox`, `material`), os e-ink (`eink-grafite`,
`eink-papel`, `eink-gruvbox`, `eink-gruvbox-claro`, `eink-everforest`, `eink-everforest-claro`,
`eink-dracula`, `eink-dracula-claro`), o
`orbital`, na mesma estrutura dos e-ink, e as de fósforo âmbar (`ambar`, `laranja`, `ambar-claro`) ficam como opção, pelo `--fosforo` e pelo
`F9`.

- A tela pega toda cor da `Paleta` (`p.fg`, `p.brilho` etc.), e nunca de `Color::Rgb` ou de cor
  nomeada solta no código. Assim a troca de paleta pega a tela inteira.
- As cores do realce de sintaxe (`sintaxe_*`) são papéis como os outros: cada tema dá a cada
  um a cor que a especificação dele dá às palavras-chave, aos textos, aos números etc.
- Cor nova numa paleta segue os valores da especificação do tema dela (a do Dracula, a do
  repositório oficial de cada um dos outros), e não um tom inventado. Cada tema de várias cores
  fica num módulo de `src/tema.rs` com a lista `ESPEC` das cores que usa, e o teste
  `so_com_cores_da_especificacao` confere. Os e-ink e o `orbital` foram desenhados no rtc e
  aprovados pela pessoa: a especificação deles é a lista de cores de cada um no módulo `eink`, e cor nova neles
  passa pela pessoa antes. O teste não pega cor nova nos e-ink, porque a lista sai das mesmas
  cores que montam a paleta. Os temas de arquivo (`~/.config/rats/claude/temas/`) são da pessoa, e
  nenhuma regra daqui vale para as cores deles. Um arquivo com o nome de um tema do rtc toma o
  lugar dele (`temas::listar` e `temas::achar`): é como a pessoa ajusta um tema do rtc sem
  recompilar.
- Como num tema do VS Code, a `Paleta` tem a base (`fg`, `brilho`, os fundos) e as cores de papel
  (`sucesso`, `erro`, `aviso`, `info`, `acento`, `andamento`, `mais`, `menos` e as do markdown).
  A tela pede o papel (`p.erro`), e não a cor (vermelho): cada paleta decide a cor de cada papel,
  e os fósforos âmbar os põem nos três tons deles. No Dracula, os papéis seguem o `dracula.yml`
  do tema oficial do VS Code; nos outros, as cores que o próprio tema dá ao erro, ao aviso e ao
  diff.
- A exceção é o terminal embutido (`src/terminal.rs`): as 16 cores ANSI saem dos matizes do
  tema (`tema::cores_terminal`), e o texto e o fundo, da `Paleta`; as 256 e as RGB que um programa
  pede são conteúdo dele e passam como são. Nas paletas de fósforo, essas também viram tons da
  paleta.

## Trava de cobrança

O app só fala com o Claude pela assinatura. Chave de API, provedor de nuvem, conta sem assinatura,
modo rápido e uso extra travam a sessão até a pessoa digitar `AUTORIZO`. A autorização nunca vai
para o disco. Uma mudança no agente ou na abertura de sessão não pode criar um caminho em que uma
mensagem saia antes da checagem da conta. Na dúvida, a sessão trava.

## Arquivos que o app lê e escreve

- Do Claude Code, o app **só lê**: `~/.claude/projects/` (sessões), `~/.claude/sessions/`
  (status das sessões vivas) e `~/.claude/history.jsonl`, ou os mesmos dentro da pasta da conta
  escolhida. Ele não escreve nas configurações do Claude Code. A exceção é a conta nova, que o
  rtc cria: a pasta dela nasce vazia ou com a cópia do que a global tem em
  `contas::COPIADOS_DA_GLOBAL` e do `settings.json`. Depois disso, o rtc só escreve na
  subpasta `rtc/` dela (as preferências, os environments e o histórico, veja abaixo), e o resto
  é do Claude Code. As pastas de cada conta saem de `contas::locais`.
- Do app do Claude (desktop), o app **só lê** `~/.config/Claude/ccd-session-presets.json` (os
  environments, em `src/environments.rs`, que dão nome e cor aos grupos da lista e o modelo, o
  esforço e as pastas extras, `--add-dir`, das sessões do projeto). O formato é interno e não
  tem documentação: se o arquivo some ou muda, a lista fica só com os projetos e as sessões, com
  as preferências do rtc. O que vai para o `claude` passa pelo filtro de `configuracao`.
  O environment criado no rtc não vai para esse arquivo, e sim para o `environments.json` do rtc.
- O que é do app fica em `~/.config/rats/claude/` (`preferencias.json`, a trava dele,
  `preferencias.lock`, `environments.json`, com os environments criados no rtc, a trava dele,
  `environments.lock`, e `tema.json`, com o tema escolhido no `F9`) e em `~/.local/state/rats/claude/`
  (`historico.jsonl`). Da pasta `~/.config/rats/claude/temas/`, com os temas da pessoa, o app **só lê**.
  Nas contas que não são a global, as preferências, os environments e o histórico ficam em
  `~/.config/rats/claude/contas/<nome>/rtc/`, e o cache em `~/.cache/rats/claude/contas/<nome>/`. O `tema.json` e
  a pasta de temas não mudam com a conta: valem para todas, e os caminhos deles ficam em
  `src/temas.rs` (`temas::arquivo_escolhido` e `temas::pasta`). As pastas ficam em
  `src/locais.rs`. Os environments não são um campo das preferências porque um rtc mais velho,
  ainda aberto, grava as preferências só com os campos que conhece.
- O rtc não lê nem escreve nas pastas do RBC (`~/.config/rbc/` e as outras).
- O cache, que pode ser apagado a qualquer hora, fica em `~/.cache/rats/claude/`: os PNGs dos
  diagramas (`mermaid/`), as imagens copiadas para abrir no visualizador do sistema
  (`imagens/`) e os comandos e os modelos da última conexão (`catalogo.json`, em
  `src/catalogo.rs`), que as sessões reabertas mostram antes de subir o processo.

## Build e testes

```sh
cargo build
cargo build --features janela
cargo test
```

- Todo PR passa no `cargo test` e compila sem avisos, com e sem `--features janela`, e o
  `cargo clippy --all-targets --features janela` fica sem avisos.
- Os testes da lógica não usam rede nem o `claude`. Os do app e do agente (`src/app/testes.rs`)
  rodam o protocolo de verdade contra um Claude Code de mentira, um script em shell que segue um
  roteiro e anota o que recebeu. Comportamento novo no protocolo ganha um caso nesse roteiro.
- Os scripts em shell passam no `sh -n` e rodam no `dash` (POSIX, sem bashismo).
- **Não rode `cargo fmt`.** O código não segue o rustfmt (as linhas vão até umas 150 colunas,
  arrumadas à mão), e o `cargo fmt` reescreveria centenas de trechos. Siga o formato do arquivo
  que estiver editando.

## Instalar a versão nova

As sessões do Claude Code rodam dentro do próprio rtc. Para testar uma mudança na prática, instale
o binário e reabra o rtc:

```sh
cargo install --locked --path <worktree> --features janela
```

Sem `--features janela`, o binário perde o modo janela, e o atalho do menu para de abrir. A pasta
do clone não roda build, então a instalação sai de um worktree, como manda a regra global de
worktrees.

## Convenções

- Tudo em português: nomes no código, comentários, mensagens na tela, commits e PRs.
- Cada módulo abre com um comentário `//!` que diz o que ele faz e por quê. Comentários explicam
  o motivo, e não repetem o código. Nos comentários, código vai entre crases duplas
  (``` ``assim`` ```), como no resto do projeto.
- Mudança visível para quem usa (tecla, tela, opção, arquivo novo) atualiza o README e acrescenta
  uma linha em `## Não lançado` no `CHANGELOG.md`, na subseção do tipo dela, com o número do PR,
  no mesmo PR (veja `## Versões e releases`). O número só existe depois do `gh pr create`: a linha
  pode ir no commit da mudança, e o número entra num commit logo depois de abrir o PR, antes do
  review.
- Commits com o verbo no presente, dizendo o que a mudança faz: "Abre toda sessão nova no modo de
  permissão auto", "Corrige o que o review do modo janela achou".
- Branches com nome curto em português (`atalho-janela`, `ordem-projetos`). Os PRs vão para a
  `develop` (veja `## Branches do remoto`). O corpo do PR tem `## O que muda` e `## Testes`,
  `## O que ainda falta` quando sobra algo, e `## Achados recusados` quando a sessão recusou um
  achado do code review.

## Branches do remoto

- A `main` é a branch estável, de produção. Ela só anda quando uma versão é lançada, em
  fast-forward até a `develop`, pelo `scripts/lancar-versao.sh`. Nenhum PR vai para ela.
- A `develop` é a branch de testes. Os PRs das sessões vão para ela, e nunca direto para a `main`.

## Versões e releases

Cada versão tem uma tag `vX.Y.Z` na `main` e uma release no GitHub, com as notas da seção dela no
`CHANGELOG.md` e o binário para Linux compilado com `--features janela`. A sessão só lança uma
versão quando a pessoa pede. O número é automático: sai do tipo das linhas de `## Não lançado`.

- **Cada PR escolhe o tipo da linha dele no `CHANGELOG.md`**, pela subseção em que a põe:
  `### Mudanças incompatíveis` (o que quebra o jeito de usar de antes) sobe o X, `### Novidades`
  (o que acrescenta ou muda sem quebrar) sobe o Y e `### Correções` sobe o Z. Enquanto o X é 0,
  uma mudança incompatível sobe o Y, como no Cargo, e a 1.0.0 fica para quando a pessoa decidir.
  As subseções vão nessa ordem, e só as que têm item. O `tests/changelog.rs` confere o formato.
  Ele também confere que a seção de uma versão lançada fica como estava na tag: a linha de um PR
  que trouxe a `develop` depois do lançamento vai para `## Não lançado`, e não para a versão que
  já saiu sem ela.
- **O script lança**, num worktree com o HEAD solto na `origin/develop` (o da própria sessão
  serve, antes do último passo da sessão: depois de um `git fetch`, `git switch --detach
  origin/develop`). Primeiro `sh scripts/lancar-versao.sh --ensaio`, que calcula o número,
  prepara, roda o `cargo test`, compila e empacota sem fazer commit nem mandar nada, e depois
  `sh scripts/lancar-versao.sh`.
  Ele troca o `version` do `Cargo.toml` e o do `Cargo.lock`, muda o título `## Não lançado` para
  `## X.Y.Z — dd/mm/aaaa` e abre acima dele um `## Não lançado` vazio. Com o `cargo test` e o
  binário passando, faz o commit "Prepara a versão X.Y.Z" e abre e mergeia o PR dele na
  `develop`. Depois avança a `main` até o merge, põe a tag e publica a release.
- **O PR da versão não passa pelo `## Do fim da implementação ao merge`**: ele só tem o número e o
  título da seção, feitos pelo script, que roda os testes e compila antes de abri-lo.

O script usa o `gh` com login e comandos que dependem da API GraphQL do GitHub (`gh repo view`,
`gh pr create`, `gh pr merge`), e por isso roda na máquina da pessoa, e não numa sessão do Claude
Code na nuvem, onde só a API REST (`gh api`) funciona. Na nuvem, a sessão faz os mesmos passos à
mão pela REST: o PR da versão, o merge, o avanço da `main`, a tag e a release com o pacote.

O script recusa rodar na pasta do clone, com mudança fora de commit, fora da `origin/develop`, com
item de `## Não lançado` fora das três subseções, com a branch `versao-X.Y.Z` já no remoto, sem
nada a lançar, quando a versão do `Cargo.toml` ainda não saiu por inteiro (sem tag no remoto ou
com a release em rascunho) e quando a `main` não avança em fast-forward. Se ele recusar, a sessão para e pergunta, sem forçar. Se ele falhar depois do merge
do PR da versão, a mensagem diz de que commit rodar de novo para lançar a versão que ficou na
`develop` sem tag.

## Do fim da implementação ao merge

Depois da implementação e dos testes (tudo o que pede a seção `## Build e testes` passando), a
sessão segue esta ordem:

1. **Faz o commit e o push** da branch da sessão (`git push -u origin <branch>`). Sem o push, o
   review lê o PR antigo no GitHub, e o merge leva a branch sem o que ficou só no disco.
2. **Abre o PR** para a `develop`, com `gh pr create --base develop`. O `--base` vai explícito
   para que o PR nunca caia na `main`, mesmo se a branch padrão do GitHub mudar.
3. **Faz o code review** do PR, com o `/code-review high --max-findings default <número>`. O
   nível e o limite vão explícitos porque, sem eles, o `/code-review` repete os da última vez.
4. **Se o code review passar, faz o merge** para a `develop`, com
   `gh pr merge <número> --merge --subject "<o que o PR faz, como num commit>"`. O `--subject`
   põe em português o commit de merge, que o GitHub escreveria em inglês. Os parágrafos abaixo
   dizem quando o review passa e quando a sessão para e pergunta antes. Se o `gh pr merge`
   falhar, a sessão para e pergunta.
5. **Solta a branch e reusa ou remove o próprio worktree.** O Claude Code roda dentro do worktree
   da sessão e só retoma a sessão de dentro dele, e por isso o worktree fica com ela até o último
   passo dela. Depois de confirmar o merge (`gh pr view <número> --json state` mostrando
   `MERGED`), a sessão confere que o worktree não tem arquivo fora de commit e, se sabe ou
   suspeita que outra sessão usa a pasta (o rtc reaproveita pela chave o worktree de um card),
   para e pergunta. Ela confere isso de novo antes de reusar ou de remover o worktree, porque a
   remoção pode vir bem depois do merge. Então roda, dentro do worktree, `git fetch`,
   `git switch --detach origin/develop` e `git branch -d <branch>`, e:
   - **se ela ainda tem trabalho**, na hora de criar a próxima branch, roda `git fetch` e a cria
     ali mesmo, a partir do remoto (`git switch -c <nome> --no-track origin/develop`);
   - **quando o trabalho dela acaba**, no merge do último PR ou depois, sem branch nova, ela
     primeiro faz o que ainda falta (o corpo do PR e as notas dele) e então remove o worktree
     como último comando, numa chamada só:
     `git -C <pasta-do-clone> worktree remove <pasta-do-worktree>`. Depois dele, nenhum comando
     roda mais, porque o shell da sessão estava dentro da pasta, e a sessão não retoma mais, a
     não ser que alguém recrie a pasta (veja o README). A resposta final à pessoa vem depois do
     comando e diz se a remoção deu certo. Ela só remove o worktree que é dela (o que o rtc
     criou para ela conta).

   Nada vai com `--force` nem com `-D`. Se algum comando recusar, ou se houver arquivo fora de
   commit, a sessão para e pergunta. A branch no remoto fica. É a regra global de remoção de
   worktree, repetida aqui para quem não a tem.

O review passa quando não sobra achado `important`, nem achado de regra quebrada (veja abaixo),
que a sessão não tenha recusado. Antes de corrigir um `important`, a sessão confere o achado no
código. Se ele estiver errado, ou se contrariar o que a pessoa decidiu, a sessão recusa o achado e
anota em `## Achados recusados` no corpo do PR por que recusou e em que se apoia: na decisão da
pessoa, citada com as palavras dela e a data, ou no juízo da própria sessão. A recusa vale também
quando um review seguinte aponta o mesmo defeito, no mesmo lugar e pelo mesmo motivo. Achado novo
no mesmo trecho é achado novo. Se o achado vale, a sessão corrige, roda o que pede
`## Build e testes`, faz commit e push e roda um novo review, até passar.

Recusa não é aprovação. A sessão só mergeia sozinha com `important` recusado quando a recusa se
apoia numa decisão que a pessoa tomou na conversa desta sessão. Nota no PR e comentário no GitHub
não contam, porque toda sessão escreve com a conta da pessoa e não dá para saber quem escreveu.
Em qualquer outro caso, a sessão para antes do passo 4, mostra a recusa à pessoa e pergunta.
Quando a pessoa aprova a recusa, a sessão põe na nota as palavras dela e a data, para a pessoa
se lembrar do que decidiu se uma sessão retomada ou nova perguntar de novo. A recusa aprovada
vale nesta sessão enquanto o review apontar o mesmo defeito.

Mudança na trava de cobrança sempre passa pela pessoa antes do passo 4, mesmo com o review
limpo. A trava é tudo o que a seção `## Trava de cobrança` descreve: as três camadas (as regras
em `src/cobranca.rs` e onde o app e o agente as aplicam e interrompem o turno), a autorização com
`AUTORIZO` e o que a desfaz, e todo caminho que manda mensagem ao `claude`, esteja o código onde
estiver. Também passa pela pessoa todo achado do review que fale da trava, de qualquer
gravidade.

A aprovação de uma mudança na trava vale para o PR como a pessoa o viu. Se a branch muda depois
(uma correção ou a `origin/develop` que entrou), a sessão pergunta de novo antes do passo 4.

Achado de regra quebrada, de qualquer gravidade, é o que aponta uma regra deste `AGENTS.md` ou das
instruções globais da pessoa quebrada pela mudança, como o README que não acompanhou. Ele segura o
merge e segue as regras de um `important`, inclusive as de recusa. A exceção é o que só se corrige
com push forçado ou com outro PR: a mensagem de um commit que já foi para o GitHub e o nome da
branch. Esses vão para `## O que ainda falta` e não seguram o merge. Commit fora da convenção que
ainda não foi para o GitHub a sessão corrige antes do push.

Os outros `nit` e `pre_existing` que não falam da trava não seguram o merge. A sessão só corrige
`nit` da mudança numa rodada que já vai ter um novo review, por causa de um `important` que vale,
e eles passam por esse review. Os `pre_existing` ela só corrige se a pessoa pedir. Os que ela não
corrige, de qualquer rodada, vão para `## O que ainda falta` no PR. Quando a correção pede uma
decisão que o pedido da pessoa e o código não respondem, a sessão para e pergunta.

Logo antes do merge, a sessão roda `git fetch`. Se a `origin/develop` tem commit que a branch não
tem, a sessão traz a `origin/develop` para a branch com
`git merge origin/develop -m "Traz a develop para a branch"` (e não com rebase, que pediria push
forçado), roda o que pede `## Build e testes`, faz push e volta ao passo 3. Se der conflito, ela
para e pergunta, e o commit que fecha o merge depois do conflito leva a mesma mensagem. O
`git fetch` não cobre a `develop` andar entre ele e o `gh pr merge`.
