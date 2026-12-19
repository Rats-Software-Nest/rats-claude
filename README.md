# rats-claude (`rtc`)

Interface para o Claude Code feita em Rust com [Ratatui](https://ratatui.rs/), parte do
ecossistema **rats** (Rust App TUI) da organização
[Rats-Software-Nest](https://github.com/Rats-Software-Nest). Roda no terminal (Crossterm) e numa
janela própria renderizada via wgpu (`--janela`). O executável é o `rtc`.

O tema padrão é o **rats Original**, o tema oficial do ecossistema, lido da biblioteca
[`rats-theme`](https://github.com/Rats-Software-Nest/rats-theme); os temas Dracula, Gruvbox,
Everforest, Catppuccin, Kanagawa, Osaka, Nightfox e Material, os e-ink, que imitam uma tela de
tinta eletrônica, e as de fósforo âmbar, inspiradas nos antigos terminais, ficam como opção
(`--fosforo` ou `F9`). No modo janela, a fonte padrão é a oficial do rats, a
**Monaspice Xe Nerd Font Mono**, quando está instalada.

O rats-claude nasceu do RBC, a TUI em Rust para o Claude Code, com as mesmas telas, teclas e
trava de cobrança, trazido para o ecossistema rats. Não existe Agent SDK em Rust: o rtc fala direto
com o processo do `claude` pelo mesmo protocolo que os SDKs usam por dentro
(`--input-format stream-json --output-format stream-json` e o canal de controle, que leva os
pedidos de permissão, a troca de modelo e esforço, a interrupção e o resto).

### Bibliotecas rats usadas

| Biblioteca | Para quê |
| --- | --- |
| [`rats-theme`](https://github.com/Rats-Software-Nest/rats-theme) | O tema rats Original (cores e papéis semânticos, realce Rust Gold). |
| [`rats-config`](https://github.com/Rats-Software-Nest/rats-config) | A pasta de configuração do ecossistema (`~/.config/rats/`). |
| [`rats-assets`](https://github.com/Rats-Software-Nest/rats-assets) | A família tipográfica oficial, a preferida no modo janela. |
| [`rats-core`](https://github.com/Rats-Software-Nest/rats-core) | A identificação da aplicação (`AppInfo`). |

O ciclo de eventos do rtc ainda é o dele (Tokio com o `EventStream` do Crossterm e o loop do
winit), e não o de `rats-runtime`, `rats-terminal`, `rats-input` e `rats-wgpu`; o AGENTS.md diz
por quê e o que falta para a troca.

## Como rodar

Precisa do Rust (1.92+) e do Claude Code com login feito (`claude` no terminal).

```sh
cargo build --release
./target/release/rtc ~/Projects/minha-pasta
```

Sem pasta, o rtc abre na pasta atual. Aberto na pasta pessoal (como pelo atalho do menu),
ele vai para o projeto onde você mandou a última mensagem na conta escolhida (guardado nas
preferências dela). As sessões não ficam presas a essa pasta: `^n` escolhe o projeto de cada
sessão nova.

Os caminhos deste README são os da conta global. Nas outras, o que o Claude Code guarda fica em
`~/.config/rats/claude/contas/<nome>/` no lugar do `~/.claude/`, o que o rtc guarda (as preferências, os
environments e o histórico) fica em `~/.config/rats/claude/contas/<nome>/rtc/`, e o cache em
`~/.cache/rats/claude/contas/<nome>/` (veja [Contas](#contas)).

O `~/.config/rats/claude/preferencias.json` guarda o modelo e o esforço das sessões novas
(`F2`), os grupos recolhidos e a ordem dos grupos da lista, o último projeto usado e as sessões
abertas, com a que estava ativa (veja **Fechar e reabrir**, mais abaixo). O arquivo é só do rtc:
apagá-lo volta tudo ao padrão, sem mexer nas configurações do Claude Code. Ao lado dele, o
`preferencias.lock` (vazio) é a trava que impede duas janelas do rtc de gravar ao mesmo tempo e
desfazer a mudança uma da outra. Os environments criados no rtc ficam num arquivo à parte, o
`~/.config/rats/claude/environments.json` (com a trava `environments.lock`), para uma
janela de um rtc mais velho, que grava as preferências sem conhecê-los, não os apagar. O tema
escolhido no `F9` também fica à parte, no `~/.config/rats/claude/tema.json`, e os seus temas, na pasta
`~/.config/rats/claude/temas/` (veja [Cores](#cores)). Os dois valem para todas as contas: a tela de
contas já abre no tema escolhido.

O rtc não lê nem muda as pastas do RBC (`~/.config/rbc/` e as outras): os dois podem ficar
instalados lado a lado, e nada passa de um para o outro.

Opções: `--fosforo rats-original|dracula|gruvbox|everforest|catppuccin|kanagawa|osaka|nightfox|material|eink-grafite|eink-papel|eink-gruvbox|eink-gruvbox-claro|eink-everforest|eink-everforest-claro|eink-dracula|eink-dracula-claro|orbital|ambar|laranja|ambar-claro`,
ou o nome de um tema seu (o tema desta abertura, sem guardar; padrão: o escolhido no `F9`, ou
`rats-original`; veja [Cores](#cores)),
`--modelo opus|sonnet|haiku` (vence o modelo guardado pelo `F2`, mas não o do environment do
projeto; veja **Tela**), `--sem-avisos`, `--sem-som` e
`--sem-worktree` (veja abaixo). A variável `RTC_CLI` troca o executável do Claude Code
(padrão: `claude` no PATH).

## Contas

O rtc abre sempre na tela de contas, mesmo quando só existe uma: você escolhe a conta das sessões
e só então ele mostra as sessões, as preferências e o histórico dela. Cada conta é um Claude Code com
login, conversas, memória, histórico e environments só dela, para contextos que não podem se
misturar (clientes diferentes, por exemplo). A conta vale até fechar o rtc, e o cabeçalho mostra
o nome dela ao lado do selo ` rtc `. Outra janela do rtc pode estar em outra conta.

- **global:** a conta que já vem, e a única até você criar outra. É o Claude Code instalado na
  máquina, como ele é fora do rtc: o `~/.claude` e o `~/.claude.json`, com as suas skills, o seu
  `CLAUDE.md` e o seu login, e as preferências do rtc em `~/.config/rats/claude/`. As sessões dela não
  recebem o `CLAUDE_CONFIG_DIR`: se ele vier do ambiente, o rtc o tira, porque com ele o Claude
  Code leria outra pasta. Quem usava o rtc com a variável apontando para outra pasta do Claude
  Code cria uma conta e, com o rtc fechado, move o conteúdo daquela pasta para a da conta.
- **As outras:** cada uma fica em `~/.config/rats/claude/contas/<nome>/`, que vai como `CLAUDE_CONFIG_DIR`
  para todo `claude` da conta e para o terminal embutido (`` ^` ``). As preferências, os
  environments e o histórico do prompt do rtc ficam em `~/.config/rats/claude/contas/<nome>/rtc/`, e o
  cache em `~/.cache/rats/claude/contas/<nome>/`. Os environments do app do Claude (desktop) são da
  global, e não aparecem nelas. As credenciais que o Claude Code lê do ambiente
  (`CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_API_KEY` e `ANTHROPIC_AUTH_TOKEN`) valem para a máquina,
  e passariam por cima do login da conta: o rtc as tira do ambiente do `claude` e do terminal
  dessas contas.

Na tela, `↑`/`↓` escolhem, Enter (ou o clique) abre a conta, e cada linha mostra o e-mail e o
plano do login, que o rtc pergunta ao `claude auth status`, ou "sem login". `n` (ou a linha
"+ conta nova") abre a caixa da conta nova: o nome leva letras, números, `-`, `_` e `.`, e a
opção "copiar skills, comandos, plugins e tema da global" (espaço marca) traz da global as pastas
`skills`, `commands`, `agents`, `plugins` (sem o `synced`, que é da conta), `themes`, `hooks` e
`scripts` e o `settings.json`, sem o que é do login da global (o `remote`, o `apiKeyHelper`, o
`forceLoginOrgUUID`, o `forceLoginMethod` e as credenciais do `env`). Os caminhos para essas
pastas no `settings.json` e nos JSON dos plugins passam a apontar para a pasta da conta, na mesma
forma (`~/.claude/hooks/` vira `~/.config/rats/claude/contas/<nome>/hooks/`, e o absoluto continua
absoluto), para ela não rodar os hooks e os plugins da global; os que apontam para outro lugar do
`~/.claude` (o script da linha de status, por exemplo) continuam lá. É cópia, e não link: mudar um hook numa
conta não muda as outras. Um link na global (uma pasta ou um hook vindo de um repositório de
dotfiles) vem como o arquivo ou a pasta para onde ele aponta. Continuam link só o que aponta para
dentro da própria pasta copiada (para o lugar certo da cópia) e o que aponta para uma pasta que
tem a pasta pessoal ou a própria conta dentro (`~`, `~/.config`), que não dá para copiar.
Sem a opção, a conta nasce vazia. O login, as conversas, a memória, o `CLAUDE.md` e o
`settings.local.json` nunca vêm.

A conta sem login (a que acabou de nascer, ou a que o `claude auth status` diz que não tem) abre
com o terminal embutido rodando o `claude auth login --claudeai` dela, e a sessão nova só sobe o
processo na primeira mensagem, depois do login. A conta aberta antes de o `claude auth status`
responder também espera a primeira mensagem. A trava de cobrança vale em toda conta.

A separação é dentro do rtc, e não uma proteção: as contas são do mesmo usuário do Linux, e
qualquer programa dele lê as pastas de todas. Para apagar uma conta, feche o rtc e apague a pasta
dela em `~/.config/rats/claude/contas/` e a do cache em `~/.cache/rats/claude/contas/`.

## Worktree por sessão

Uma sessão nova aberta no clone original de um repositório git não trabalha nele. Na primeira
mensagem, o rtc faz `git fetch`, cria um worktree ao lado do clone e abre o Claude Code lá,
antes de a mensagem sair:

- **Nome:** `<clone>-<sufixo>`. Se a primeira mensagem tem a chave de um card (`/card LAUDIA-729`),
  o sufixo é o número (`~/Projects/laudia-server-729`); senão, são as primeiras palavras da
  mensagem, sem acento (`~/Projects/rtc-arruma-tela`). Se a pasta já existe, o nome ganha `-2`,
  `-3`… Com chave de card, um worktree do mesmo card que já existe é reaproveitado, e a sessão
  entra nele, desde que ele esteja numa branch do card: a primeira chave no nome da branch é a
  do card (`LAUDIA-729`, `feat/laudia-729-agenda`) ou, sem chave nenhuma, o primeiro número é o
  dele (`feat/729-agenda`). Com o HEAD solto ou noutra branch, a pasta pode ser de outro trabalho
  (a sessão que terminou um card reusa o worktree dela no próximo), e a sessão nova vai para o
  worktree do card que está na branch dele, em qualquer dos nomes, ou para o primeiro nome livre.
- **Base:** o `origin/develop` depois do fetch; sem ele, o ramo padrão do remoto (`origin/HEAD`);
  num repositório sem remoto, o HEAD do clone. O worktree nasce com o HEAD solto, e a sessão cria
  a branch com o nome que o trabalho pedir. O prompt de sistema da sessão diz em que worktree ela
  está.
- **No clone:** só o `git fetch` e o registro do worktree. A branch e os arquivos do clone ficam
  como estão.
- **Escolha:** as boas-vindas da sessão dizem se ela vai para um worktree. `F5`, ou um clique
  nessa linha, deixa a sessão no clone (para uma pergunta só de leitura, por exemplo) e liga de
  novo. Só vale antes da primeira mensagem. `--sem-worktree` faz as sessões novas começarem no
  clone, e o `F5` leva uma delas para um worktree.
- **Se falhar** (sem rede para o fetch, por exemplo), nada é enviado: um aviso no chat diz o
  motivo, e a mensagem volta para o prompt. Enter tenta de novo; `F5` antes disso deixa a sessão
  no clone.

Sessões abertas num worktree, fora de um repositório ou retomadas da lista ficam onde estão.

**Depois do merge.** A caixa AMBIENTE mostra o PR da branch da sessão (veja PR da sessão,
abaixo). Com o PR mergeado e a sessão num worktree, `^g` remove o worktree e a branch local. O
primeiro `^g` diz o que vai sair, e o segundo, em até 8 segundos, remove. O git roda a partir do
clone (`git worktree remove <pasta>` e depois `git branch -d <branch>`), sem `--force` e sem
`-D`:

- com arquivo sem commit no worktree, o git recusa, e nada sai;
- com a branch não mergeada onde o git olha, a pasta sai e a branch local fica, com a recusa do
  git no aviso;
- a branch do remoto fica como está.

O `^g` só vale com a sessão parada (sem turno nem tarefa em segundo plano) e sem outro Claude Code
na mesma pasta. A sessão fecha depois da remoção, porque a pasta dela não existe mais.

Quando a própria sessão remove, pelo git, o worktree onde abriu, o rtc não fecha a sessão. O
processo do Claude Code segue enquanto não sai, mas, depois que ele sai (uma interrupção, os 30
minutos parada), a próxima mensagem não abre outro: o erro diz que a pasta da sessão não existe
mais, porque o Claude Code só retoma a sessão de dentro da pasta onde ela abriu. Para retomar,
recrie a pasta, mesmo vazia, e a sessão segue no worktree que estiver usando.

## Modo janela (protótipo)

Compilado com a feature `janela`, o rtc também abre numa janela própria, sem terminal:

```sh
cargo build --release --features janela
./target/release/rtc --janela ~/Projects/minha-pasta
```

A tela é a mesma: o ratatui desenha a grade e o `ratatui-wgpu` a pinta na janela pela GPU, e o
winit entrega o teclado e o mouse como se viessem do terminal. A fonte é a monoespaçada do sistema
(a do GNOME) com um ponto a mais que o tamanho dela, e a DejaVu de reserva para os símbolos que
faltarem. `RTC_FONTE` (caminho
de um `.ttf`) e `RTC_FONTE_PX` (altura em pixels) trocam a fonte e o tamanho. O sino vira
o pedido de atenção da janela, e arrastar um arquivo para a janela é o mesmo que colar o caminho.

Só no modo janela, a conversa mostra imagens (veja [Imagens e diagramas](#imagens-e-diagramas)).

O que ainda falta: o `⏸` aparece como glifo vazio, e as teclas mortas e o IBus ainda não foram
testados com digitação de verdade.

### Imagens e diagramas

No modo janela, a conversa mostra as imagens por cima do texto, em resolução de pixel:

- as que você cola (`ctrl+v`) ou arrasta, embaixo da sua mensagem, também nas sessões retomadas;
- as que o Claude lê com o `Read` (um PNG, uma captura de tela), dentro do cartão da ferramenta;
- as de arquivos locais citadas no markdown da resposta (`![texto](caminho)`), com o caminho
  absoluto, com `~/` ou relativo à pasta da sessão. Endereços da rede ficam como texto;
- os blocos ` ```mermaid ` das respostas, desenhados como diagrama nas cores da paleta.

A imagem aparece no tamanho natural, reduzida sem distorcer para caber na largura da conversa e
em três quartos da altura dela. Um clique numa imagem a abre no visualizador do sistema
(`xdg-open`). O que é desenhado por cima, como a ajuda ou um aviso, esconde as linhas da imagem
que cobre.

Os diagramas saem do `mmdc` (o mermaid-cli), que precisa do Node e não vem com o app:

```sh
npm install -g @mermaid-js/mermaid-cli
# sem permissão no /usr/local, na sua pasta:
PUPPETEER_SKIP_DOWNLOAD=1 npm install -g --prefix ~/.local @mermaid-js/mermaid-cli
```

O app procura o `mmdc` no `RTC_MMDC`, no `PATH` e no `~/.local/bin`, e usa o Chrome do
sistema (`google-chrome` ou `chromium`, ou o do `RTC_CHROME`) quando há um. Assim o
mermaid-cli não precisa baixar o dele, e o `PUPPETEER_SKIP_DOWNLOAD=1` acima evita o download.
Cada diagrama leva uns segundos. Enquanto isso, a conversa mostra o código com a nota "desenhando
o diagrama…", e o PNG fica no cache (`~/.cache/rats/claude/mermaid/`, ou o da conta), pelo código e
pelas cores. Trocar a paleta desenha outro PNG. Com o código ainda chegando, o diagrama espera o bloco
fechar. Sem o `mmdc`, ou com erro de sintaxe no diagrama, fica o código com uma nota que diz o
motivo.

No terminal, a conversa não mostra imagens: a sua mensagem diz quantas foram, o cartão do `Read`
diz o tamanho da imagem, o markdown fica como `[imagem: texto]` e o diagrama, como código.

## Atalho no menu de aplicativos

```sh
cargo install --locked --path ~/rats/software/projetos/rats-claude --features janela   # instala o rtc em ~/.cargo/bin
sh scripts/instalar-atalho.sh                            # ícone e atalho no menu (só ~/.local/share)
```

O atalho, com o nome rtc no menu, abre o rtc no modo janela (`--janela`), sem terminal,
maximizado e com o ícone rtc na barra: uma janela de terminal com o prompt `> rtc` nas cores da
identidade rats. Por isso o `cargo install` leva a feature `janela`; sem ela, o script recusa instalar o
atalho. Para abrir no GNOME Terminal,
como antes: `sh scripts/instalar-atalho.sh --terminal`. Se o modo janela não abrir (sem GPU que o
wgpu use, por exemplo), o motivo aparece numa notificação do sistema. Ele não vai para a área de
trabalho. Os avisos do sistema usam o mesmo ícone. Sem pasta, ele abre no último projeto usado;
para abrir sempre numa pasta: `sh scripts/instalar-atalho.sh ~/Projects`. Depois de atualizar o código, rode de novo o
`cargo install --locked --path ~/rats/software/projetos/rats-claude --features janela`; o atalho continua o mesmo.

## Versões

O [CHANGELOG.md](CHANGELOG.md) diz o que muda em cada versão. Cada versão tem a tag `vX.Y.Z` na
`main` e uma release no GitHub, com o binário para Linux já compilado com o modo janela. Para
instalar a última versão a partir dela, sem o Rust:

```sh
cd "$(mktemp -d)"
gh release download --repo Rats-Software-Nest/rats-claude --pattern '*.tar.gz'   # sem tag: a última versão
tar -xzf rtc-*-linux.tar.gz
cd rtc-*-linux/
install -Dm755 rtc ~/.local/bin/rtc
PATH=~/.local/bin:$PATH sh scripts/instalar-atalho.sh   # o pacote traz o script, o ícone e o atalho
```

O `PATH=` na frente faz o atalho apontar para o binário que acabou de ser instalado, mesmo quando
o `~/.local/bin` ainda não está no `PATH` (no Ubuntu, ele entra no login seguinte à criação da
pasta) ou quando há um `rtc` mais velho, de um `cargo install`, no `~/.cargo/bin`. Para
abrir o rtc pelo terminal, o `~/.local/bin` precisa estar no `PATH`.

O binário é compilado na máquina de quem lança a versão e usa a glibc dela: ele não roda com uma
glibc mais velha. As notas de cada release dizem em que sistema e com que glibc ele foi compilado.

`rtc --version` mostra a versão instalada. A versão nova sai pelo
`scripts/lancar-versao.sh`, como o AGENTS.md descreve. O número segue o X.Y.Z e é automático: o
script o calcula pelo tipo das mudanças anotadas no CHANGELOG desde a última versão (as
incompatíveis sobem o X, ou o Y enquanto o X é 0, as novidades o Y e as correções o Z).

## Tela

- **Esquerda:** as sessões de todas as pastas, com o nome que você deu (ou o que o Claude gerou).
  Sem nome, a sessão aparece apagada e em itálico com a primeira mensagem que você digitou, ou com
  o comando que a abriu (`/card LAUDIA-748`), e não com a última mensagem enviada. A
  lista tem todas as que estão abertas agora na máquina, mais as recentes. Elas ficam agrupadas por
  projeto, com o nome do projeto no cabeçalho. O projeto com a sessão mais ativa fica em cima e,
  dentro dele, a sessão mais ativa. Uma sessão num worktree (`laudia-server-729`) entra no grupo
  do repositório de onde ele saiu (`laudia-server`). O git diz qual é, e um worktree já removido
  entra pelo nome, se a pasta base existe ao lado. As sessões de pastas temporárias (`/tmp`,
  `/var/tmp` e os rascunhos do app do Claude em `~/.config/Claude/scratch-workspaces`) ficam
  todas num grupo só, **temporárias**, que começa recolhido e fica no fim da lista, logo depois
  de "sem pasta". Dois projetos de mesmo nome em pastas diferentes ganham no cabeçalho a pasta de
  cima (`a/scratchpad`, `b/scratchpad`). Um projeto que tem um environment no app do Claude
  (desktop) leva no cabeçalho o nome do environment (`RBC`) e uma marca `●` na cor dele, e
  todas as sessões do projeto entram nesse grupo, inclusive as abertas aqui e as dos worktrees.
  Os environments vêm de `~/.config/Claude/ccd-session-presets.json`, que o rtc só lê; os de
  SSH e de nuvem ficam de fora, e a cor sai dos tons do tema (nos fósforos, vale o realce). Se
  dois environments caem no mesmo projeto, vale o mais antigo.
  Como no app do Claude, o environment do app também configura as sessões do projeto. A sessão
  nova abre com o modelo e o esforço dele, no lugar dos guardados pelo `F2` (que avisa disso)
  e do `--modelo`; o que o environment não diz sai dos padrões que o app guarda para a conta
  (sem esforço em nenhum dos dois, vale o padrão do Claude Code para o modelo do environment).
  O modelo do environment só vale se está no catálogo da conta, o mesmo do `F2`: um modelo de
  fora, ou o catálogo da conta ainda não visto (antes da primeira conexão), deixa o modelo e o
  esforço do `F2`.
  Toda sessão do projeto, nova ou retomada, acessa também as pastas extras dele (`--add-dir`),
  as que existem. Para já subir com elas, o processo do Claude Code espera os environments serem
  lidos e a pasta ter projeto (no máximo 5 s; depois disso, ele abre sem o environment, com um
  aviso no chat), e o que se envia até lá espera na fila. Com um environment do rtc mais antigo
  no mesmo projeto, ele dá o nome ao grupo, e a configuração continua a do app.
  A sessão retomada fica com o modelo dela, e o modelo ou o esforço escolhido na sessão (`F2`,
  `/model`, `/effort`) não volta ao do environment. Duas configurações do environment ficam de
  fora: o worktree, porque a sessão nova no clone continua indo para um worktree (`F5`,
  `--sem-worktree`), e o modo rápido, que um environment nunca liga, por causa da trava de
  cobrança.
  O rtc também cria environments seus, só com o nome, a cor e a pasta: a última linha do
  seletor de projeto (`^n`), "+ novo environment", ou `e` na lista (para o projeto da linha
  destacada) abrem a caixa do environment novo. A pasta já vem preenchida; `↑`/`↓` (ou o clique)
  trocam de campo, Tab completa a pasta (com `/` no fim, desce para dentro dela), `←`/`→` (ou
  o clique, de novo) trocam a cor, `ctrl+v` cola no campo, e Enter ou o botão "criar" criam. A caixa começa numa cor que nenhum grupo usa, e recusa nome vazio,
  pasta que não existe, pasta temporária, a raiz (`/`) e projeto que já tem environment (o mais antigo é que
  valeria). O environment do rtc fica em `~/.config/rats/claude/environments.json`, e não
  no arquivo do app do Claude, onde o app aberto o apagaria ao gravar: por isso ele não aparece
  no app do Claude. Ele só dá nome e cor ao grupo, e não muda o modelo, o esforço nem nada do
  que vai para o Claude. `E` na lista apaga o environment do rtc do grupo da linha
  (duas vezes, para confirmar); os do app do Claude se mudam e se apagam por lá.
  A linha de baixo mostra quando foi, a pasta
  quando ela não é a do projeto (o worktree) e a branch, e avisa quando a sessão está aberta em
  outro terminal. Cada grupo mostra as sessões em execução (trabalhando, esperando você ou com o
  processo aberto, aqui ou em outro terminal) e a sessão da tela, e completa com as mais recentes
  até ter 6. As reabertas pelo rtc e as abertas só para ler, sem processo, não seguram lugar: elas
  aparecem com a data e o estado do transcript, como as outras paradas. As outras
  ficam atrás da linha "… mais N sessões" no fim do grupo, que leva a `↯` quando alguma delas foi
  interrompida. Enter ou clique nela mostram o grupo inteiro, e a linha vira "‹ mostrar menos". O
  grupo inteiro vale até fechar o rtc, e a pesquisa acha também as sessões escondidas.
  Enter ou clique no cabeçalho recolhem e abrem o grupo; `←` recolhe o grupo da
  linha destacada e `→` abre. Recolhido, o cabeçalho mostra quantas sessões o grupo tem e o
  símbolo de quem está trabalhando, esperando você ou foi interrompido. Os grupos recolhidos
  ficam guardados em `~/.config/rats/claude/preferencias.json`.
  Os grupos ficam na ordem em que apareceram, e você pode mudá-la: `alt+↑` e `alt+↓` sobem e
  descem o grupo da linha destacada. Com o mouse, arraste o cabeçalho: o grupo passa por outro
  quando o ponteiro cruza o meio dele. O arrasto só alcança os grupos que estão na tela, e não rola
  a lista. O clique parado no cabeçalho continua recolhendo e abrindo o grupo, quando o botão sobe.
  "sem pasta" e as temporárias ficam sempre no fim. A ordem fica guardada no mesmo arquivo. Outra janela
  do rtc aberta ao mesmo tempo só a vê quando abrir de novo, quando entra um projeto novo na lista
  dela ou quando ela mesma muda um grupo de lugar.
  O `+` no fim do cabeçalho de um grupo abre uma sessão nova na pasta do projeto (o repositório
  principal, não o worktree). Com a lista em foco, `+` ou `n` fazem o mesmo para o grupo da linha
  destacada. A linha "+ nova sessão" abre o seletor de projeto, como o `^n`.
  `/` na lista (ou a linha "/ pesquisar", logo abaixo de "+ nova sessão") pesquisa as sessões:
  cada palavra precisa estar no nome, na linha de baixo (hora, pasta, branch), no projeto, no
  environment, ou ser um pedaço do **código da sessão**, o id do Claude Code que outras sessões
  citam (`95cef2ff-9540-4c55-9faf-512841dbcffe`). Maiúsculas e acentos não contam. O pedaço do
  código precisa ter 8 algarismos seguidos em comum com o id, sem contar os hífens (`95cef2ff`, o
  primeiro bloco), para um número curto ou uma palavra não casarem com o id de sessões ao acaso. O
  id inteiro acha só a sessão dele, e não outra com um pedaço em comum. Pontuação e rótulos
  grudados no id copiado (`(95cef2ff).`, `claude-95cef2ff`, um trecho de JSON) não atrapalham. Ele procura em todas as sessões do disco
  que têm alguma mensagem, e não só nas que estão na lista: uma sessão antiga aparece no grupo do
  projeto dela enquanto a pesquisa durar (aberta, ela fica na lista). Enter
  abre a primeira encontrada e `↓` desce para elas; apertados enquanto o texto colado ainda não
  chegou, ou antes de a procura no disco terminar quando o código não é de uma sessão que já
  está na lista, eles não fazem nada e pedem a tecla de novo. Esc apaga o texto (de novo, volta
  à lista). `ctrl+v` cola o texto na pesquisa, ou na linha "/ pesquisar" da lista, também no
  modo janela; ele lê a área de transferência pelo `wl-paste`, pelo `xclip` ou pelo `xsel`, e
  avisa quando falta o programa ou quando ele falha. `ctrl+u`, `ctrl+w` ou `ctrl+k` que apagam
  a pesquisa enquanto o `ctrl+v` ainda lê desistem da colagem, como o Esc.
  A lista se atualiza sozinha a cada poucos segundos. O símbolo ao lado do nome mostra o que a
  sessão está fazendo, inclusive as abertas em outro terminal (o status vem do registro do
  Claude Code em `~/.claude/sessions`):
  - roda girando: trabalhando, ou com tarefa em segundo plano;
  - `✓`: terminou;
  - `!`: esperando você (um pedido de permissão ou a trava de cobrança);
  - `↯`: interrompida. O processo morreu no meio do trabalho (o computador desligou, o processo
    foi morto) e nenhum outro está com a sessão aberta. O rtc vê isso no fim do arquivo da
    conversa, que acaba numa ferramenta ainda sem resultado, num resultado, numa mensagem sua,
    num comando `/` de skill ou no relatório de um agente ainda sem resposta, ou com uma tarefa
    em segundo plano (um gate, um agente) que começou no último turno e não avisou que acabou
    nem foi parada. O `esc` não conta: ele fecha o turno de propósito. Fechar a sessão com uma
    tarefa do último turno ainda rodando (um servidor de pé, por exemplo) também marca. A sessão só
    ganha a marca quando foi gravada antes de o computador ligar ou está parada há 30 minutos,
    porque uma rodada sem interface (`claude -p`, o Agent SDK) pode não aparecer no registro.
    Isso vale também para a sessão do próprio rtc cujo processo caiu. A marca fica
    enquanto a sessão só está aberta para ler no rtc, e sai quando o Claude volta a trabalhar nela
    ou quando outro processo do Claude Code a abre, mesmo parado (um `claude --resume` em outro
    terminal). Se esse processo fechar sem o Claude ter trabalhado, a marca volta. A legenda
    embaixo da lista explica o `↯`.
- **Centro:** a conversa da sessão aberta. A resposta aparece enquanto o Claude escreve, com o
  markdown desenhado (títulos, listas, código com realce de sintaxe, tabelas e, no modo janela,
  imagens e diagramas do Mermaid). Antes da resposta aparece, apagado e em
  itálico, o **pensamento** do Claude: o resumo que a API gera do raciocínio, pedido ao abrir a
  sessão (`thinking_display: summarized`). Ele chega ao vivo e fica no histórico das sessões
  novas. As sessões antigas guardaram o pensamento vazio, e nelas ele não aparece.
  As ferramentas ficam juntas num cartão, e o código que elas inserem aparece inteiro embaixo da
  linha de cada uma: as trocas do Edit e do MultiEdit (`-` sai, `+` entra), o conteúdo do Write e
  da célula do NotebookEdit, e o comando do Bash quando ele tem mais de uma linha ou não cabe na
  linha. Pedidos de permissão aparecem como um seletor dentro do chat (S, A ou N), não como janela por cima. Quando o Claude faz uma pergunta de
  múltipla escolha, ela também vira um seletor no chat: Enter ou o número escolhem, "Outra
  resposta" deixa escrever, e Esc não responde (o Claude segue sem a resposta). `PgUp`/`PgDn` e a
  roda do mouse rolam a conversa.
- **Direita:** a caixa AMBIENTE (máquina, pasta, branch, o PR da branch e o Remote Control), uso
  (a porcentagem do contexto, limites de 5h e da semana, tokens, cache e ritmo por minuto),
  tarefas e servidores MCP. A porcentagem dos limites de 5h e da semana é a mesma do `/usage`:
  o app a pede ao Claude Code ao abrir a sessão e no fim dos turnos, no máximo a cada 30 s, sem
  falar com o modelo, e para de tentar sozinho depois de três falhas seguidas. Isso pede um
  Claude Code que responda ao pedido sem segurar o prompt (o que lista `get_usage_detached_v1`
  no `initialize`); com um mais antigo, o número só aparece quando o uso chega perto do limite.
  O aviso e o "limite atingido" vêm do Claude Code durante o turno e valem até a janela renovar.
  Sem nenhuma janela de 5h aberta, a de 5h diz "nenhuma janela aberta".
  Quando há algo rodando em segundo plano (um comando ou um agente), aparece o painel
  **EM SEGUNDO PLANO**: a descrição, o tipo, há quanto tempo roda e, num agente, a última
  ferramenta que usou. `F4` leva o foco para lá, Enter para a tarefa escolhida e Esc volta ao
  prompt. Quando uma tarefa termina, falha ou é parada, uma linha no chat diz isso, com o resumo.

Em janelas estreitas a coluna da direita some primeiro (abaixo de 118 colunas), depois a das
sessões (abaixo de 84).

**Painel de diff.** `^d` mostra, no lugar da conversa, o que a sessão aberta mudou desde o ramo
de onde saiu: a base é o `merge-base` do HEAD com o ramo que a branch segue (um épico, por
exemplo), ou com o `origin/develop` (sem ele, com o `origin/HEAD`). Num worktree criado pelo
rtc, é o commit de onde ele nasceu. A branch que segue a si mesma no remoto (depois de um
`push -u`) usa a `develop`. Num repositório sem nenhum commit, entra tudo o que está no índice. Entram os
commits da sessão, o que ainda não tem commit e os arquivos novos que o git ainda não conhece (fora
do `.gitignore`). Sem remoto, é só o que não tem commit. O título resume: a base, quantos commits,
quantos arquivos e as linhas que entram e saem. Cada arquivo abre com uma faixa (`+` e `−` dele), e
as linhas seguem as cores do cartão do Edit (no Dracula, verde entra, vermelho sai e o cabeçalho
de cada trecho fica ciano). `↑↓` (ou `j`/`k`), `PgUp`/`PgDn`, espaço e a roda do mouse rolam; `Home`/`End` vão ao começo e ao fim; `Tab` vai ao arquivo seguinte e `Shift+Tab` ao
anterior; `r` relê; `Esc`, `q` ou `^d` fecham. O diff é relido quando um turno da sessão termina
com o painel aberto. O prompt continua embaixo: `^l` leva o foco para ele, e um clique no painel o
traz de volta. Trocar de sessão fecha o painel. Linhas mais largas que o painel são cortadas, e o
diff para em 20 mil linhas.

**Terminal.** `` ^` `` (ou `F12`) abre um terminal embaixo do prompt, como o do VS Code: um shell
de verdade (o seu `$SHELL`) num PTY, na pasta da sessão aberta. Cada sessão tem o seu: trocar de
sessão mostra o terminal da outra. A primeira vez abre o shell e leva o foco para ele; com o foco
no terminal, `` ^` `` o esconde e volta ao chat (ao cartão que espera você, ou ao prompt), e o
shell continua rodando até a próxima vez.
Com o terminal à vista e o foco em outro lugar, `` ^` `` (ou um clique nele) leva o foco de volta.
Muitos terminais mandam o `` ^` `` como `^espaço`, que também vale, e no teclado ABNT2, onde a
crase é tecla morta, o modo janela a reconhece.

- Com o foco no terminal, todas as teclas vão para o shell, inclusive `esc`, `^c`, `^l`, `^q` e
  as teclas F; só o `` ^` ``, o `^espaço` e o `F12` ficam com o painel. Num programa que usa o
  `^espaço` (o `set-mark` do emacs), ele esconde o terminal.
- Sem lugar na tela (uma janela baixa, um seletor aberto), o painel some até caber de novo, e o
  que se digita nele nesse meio-tempo é descartado: não vai para o shell escondido nem para o
  prompt.
- `Shift+PgUp`/`Shift+PgDn` e a roda do mouse rolam o histórico (10 mil linhas). Num programa de
  tela cheia (`less`, `vim`), o `Shift+PgUp`/`Shift+PgDn` vai para o programa, e a roda manda
  setas.
- `Shift+Insert` ou `ctrl+shift+v` colam a área de transferência, e arrastar com o mouse copia,
  como no resto da tela. O `ctrl+shift+c` não faz nada, para não virar um `^c` que para o
  programa.
- Enquanto você digita no terminal, um pedido de permissão, uma pergunta do Claude ou a trava de
  cobrança não tiram o foco dele: um aviso diz que o Claude espera você, e `` ^` `` leva ao
  cartão.
- `exit` fecha o shell. O foco fica parado onde ele estava, sem mandar nada a lugar nenhum, até
  você voltar ao chat com `` ^` `` ou `esc`: o que ainda vinha para o shell não cai no prompt
  nem responde um cartão. Depois disso, `` ^` `` abre outro shell.
- O título mostra a pasta em que o shell está. O shell não herda as variáveis do terminal de fora
  (`TMUX`, `VTE_VERSION`, `KITTY_WINDOW_ID`…), e recebe `TERM=xterm-256color`.
- As cores ANSI saem do tema (`F9`): o vermelho, o verde, o azul… de cada um, da especificação
  dele, sobre o fundo dele. Nas paletas de fósforo, elas e as cores dos programas viram tons do
  âmbar. Um programa que pergunta a cor do texto, do fundo ou de uma ANSI (o `nvim`, o `claude`)
  recebe a do tema, e o shell recebe o `COLORFGBG`: nos temas claros, os programas sabem que o
  fundo é claro. Nos e-ink claros, o preto ANSI é a tinta forte, e o branco, um cinza médio. O
  `COLORFGBG` é o do tema em que o shell abriu: depois de trocar entre um tema claro e um escuro,
  feche e abra o shell para os programas que só olham para ele (o `vim`, o `mc`).
- Fechar a sessão (`F8`) ou sair do app também fecham o shell.
- O shell que já abriu fica na pasta onde abriu: se a sessão for para um worktree na primeira
  mensagem, ele não vai junto.

O que ainda falta: o clique e o arrasto do mouse não vão para os programas (o `htop` e o `vim` com
mouse ligado só recebem a roda), e o painel tem altura fixa (dois quintos da coluna).

**PR da sessão.** A caixa AMBIENTE sempre tem a linha do PR. Com a sessão numa branch, ela
mostra o PR que sai dessa branch, lido pelo `gh`:
- o número e o estado (aberto, rascunho, mergeado ou fechado), ou `nenhum` quando a branch não
  tem PR (um PR que só entra nela, com ela de base, não conta);
- com o PR aberto, o CI resumido (quantos checks falharam, rodam e passaram) e o aviso de
  conflito com a base;
- depois do merge, num worktree, o `^g` que remove o worktree (veja Worktree por sessão).

O `gh` roda na pasta da sessão aberta, fora da tela e sem pedir nada. Ele roda quando a branch
aparece ou muda, depois de cada turno (o turno pode ter aberto o PR) e de tempo em tempo:
- a cada minuto;
- a cada 20 segundos enquanto o CI roda;
- a cada 5 minutos com o PR mergeado ou fechado, ou com o `gh` falhando (sem `gh auth login`,
  por exemplo).

Com o HEAD solto ou fora do git, a linha diz `nenhum`, sem perguntar ao `gh`. Numa branch, sem o
`gh` instalado, ela diz `sem gh`.

**Links para sessões.** Quando uma resposta cita outra sessão, o nome dela aparece sublinhado, e
um clique abre a sessão, como um clique nela na lista. Para isso, o RBC pede ao Claude, no prompt
de sistema, que escreva o nome como um link markdown com o id da sessão:
`[LAUDIA-134](sessao:843d07b1)`. Bastam os 8 primeiros caracteres do id, e na tela aparece só o
nome. Um id solto no texto (`843d07b1`, ou o id inteiro) também vira link quando bate com uma sessão
do disco, e assim as respostas antigas, escritas antes dessa instrução, ganham links nos ids. Um id
que não bate com nenhuma sessão, ou que bate com mais de uma, não abre nada: o clique só avisa. O
link só existe no chat: nos arquivos, commits e PRs, o Claude cita a sessão pelo nome e pelo id.

**Seleção com o mouse.** Arrastar marca o texto (invertido na tela), e soltar o botão copia para
a área de transferência (`wl-copy` no Wayland, senão `xclip` ou `xsel`). Funciona igual na
janela e no terminal. A seleção anda linha a linha, como a de um terminal, e fica presa ao painel
onde começou: a lista de sessões e a lateral não entram no meio da conversa. Clicar e soltar no
mesmo lugar não copia nada, e arrastar a partir de algo clicável (um botão, uma opção de cartão)
é só um clique. Há duas exceções. O link de sessão abre só no clique parado, e arrastar a
partir dele seleciona, para copiar um id. O cabeçalho de um grupo da lista também espera o botão
subir, e arrastado muda o grupo de lugar. O destaque sai no próximo clique, tecla ou rolagem, e quando a tela muda de
tamanho. Só vale o que está na tela: arrastar até a borda não rola a conversa. No terminal, Shift com o mouse ainda usa a seleção do próprio
terminal.

**Copiar um bloco de código.** Todo bloco de código de uma resposta tem um botão `copiar` no canto
direito da primeira linha (ou numa linha só dele, em cima, quando o código dessa linha chega ao
canto). Um clique põe o código inteiro na área de transferência, como ele veio na resposta: sem as
quebras de linha que a largura da tela fez e sem o recuo da lista. O bloco que o Claude ainda está
escrevendo só ganha o botão quando fecha. A seleção com o mouse deixa o rótulo do botão de fora.

No prompt, como no Claude Code:

- Enter envia. `ctrl+j`, ou `\` seguido de Enter, quebram a linha; o prompt cresce até 10 linhas.
  Shift+Enter também quebra nos terminais que o mandam diferente do Enter (kitty, WezTerm, foot); o
  GNOME Terminal manda os dois iguais. Texto colado mantém as quebras de linha.
- `↑` na primeira linha do prompt traz a mensagem anterior, e `↓` na última volta; depois da mais
  recente, volta o que você estava escrevendo. `ctrl+r` busca no histórico pelo texto (de novo,
  passa para o próximo; Enter usa; Esc cancela). O histórico é o da pasta da sessão: junta o que
  você digitou no Claude Code (`~/.claude/history.jsonl`, só lido) com o que mandou pelo
  rtc (`~/.local/state/rats/claude/historico.jsonl`), ou os mesmos da conta escolhida.
- No fim de cada turno, o Claude Code sugere o próximo pedido, e o prompt vazio o mostra apagado,
  em itálico, no lugar do "pergunte ou peça algo…", como no app do Claude. Tab ou `→` põem a
  sugestão no prompt, para você mudar antes de mandar; Enter com o prompt vazio a manda como
  está; e é só digitar outra coisa para ela sair da frente (com ela à vista, o `?` também é texto, e não abre a
  ajuda). Uma sugestão que é um comando (`/…`), ou que não coube na linha, o Enter só põe no
  prompt, sem mandar. A sugestão some quando outro turno começa, e não aparece se você mandou uma
  mensagem no meio do turno, nem numa sessão travada pela trava de cobrança. O Claude Code não
  manda sugestão em todo turno (no começo da conversa, por exemplo). Cada sugestão é um pedido ao
  modelo fora de turno (veja o fim de `## Trava de cobrança`).
- Com o prompt vazio, Tab vai para a lista de sessões, e da lista volta ao prompt, como o `^b` e o
  `^l`. Com texto no prompt, o Tab fica nele: quem o aperta no meio do texto segue digitando, e na
  lista as letras são atalhos. Com a sugestão do Claude Code à vista, o Tab a põe no prompt, e na
  busca do `ctrl+r` ele não sai do prompt.
- `/` abre o menu de comandos da sessão (inclusive os seus personalizados), filtrando enquanto você
  digita. Setas escolhem, Tab completa, Enter usa, Esc fecha.
- `/btw <pergunta>` faz uma pergunta à parte, como o `/btw` do Claude Code: o Claude responde com o
  que já está na conversa, sem interromper o turno em andamento, e nem a pergunta nem a resposta
  entram no histórico da sessão. Ela aparece numa caixa própria no chat, que espera a resposta (pode
  levar alguns minutos) e depois a mostra. Cada `/btw` leva os anteriores da sessão como contexto,
  para perguntas em sequência. A caixa só existe na tela: reabrir a sessão do disco não a traz de
  volta. Antes da primeira mensagem da sessão o `/btw` não sai, porque ainda não há conversa, e ele
  também não leva imagens. Depois de um `/clear`, os anteriores ficam para trás. Ele passa pela
  trava de cobrança: com a trava fechada, com o aviso de que o uso extra entrou, ou com uma janela
  do plano em 100%, ele não sai (só o aviso do uso extra trava a sessão); se a trava disparar no
  meio de um turno, a pergunta para junto. Fora de um turno, a credencial é a que a checagem da
  conta conferiu ao conectar (a do `init` de cada turno só vale para os turnos). Vão como contexto
  os 10 `/btw` mais recentes. Sem resposta em 10 minutos, o app desiste e o Claude Code para também.
- `F2`, ou `/model` sem nada depois, abre o seletor de modelo e esforço acima do prompt, como o
  `/model` do Claude Code. A lista é a dos modelos da sua conta, com o nome e a descrição que o
  Claude Code dá. `↑↓` escolhem o modelo, `←→` o esforço (baixo, médio, alto, muito alto, máximo;
  só os níveis que o modelo aceita). Enter troca na sessão aberta e guarda como padrão das sessões
  novas (em `~/.config/rats/claude/preferencias.json`, sem mexer nas configurações do Claude
  Code); `S` troca só nesta sessão; Esc fecha sem mudar nada. A troca vale já no próximo turno, sem
  reabrir a sessão. `/model sonnet` e `/effort low` trocam direto, só nesta sessão. O cabeçalho
  mostra o modelo e o esforço da sessão aberta.
- `^n` (ou `F7`, a linha "+ nova sessão", um clique na pasta do cabeçalho ou na linha "^n ou clique
  aqui escolhe outro projeto" das boas-vindas) abre o seletor de projeto acima do prompt: em qual
  pasta a sessão nova abre. Em cima vem o projeto da sessão aberta, então `^n` e Enter abrem uma
  sessão nova no mesmo projeto. Depois vêm os projetos das suas sessões, o mais ativo primeiro, e
  as outras pastas ao lado deles (`~/Projects/*`, sem os worktrees). Digitar filtra pelo nome; um
  caminho (`~/…` ou `/…`) lista as subpastas dele, e Tab completa. A última linha, "+ novo
  environment", abre a caixa do environment novo (veja **Tela**). Enter abre a sessão nova na
  pasta escolhida. Se a sessão aberta ainda não recebeu nenhuma mensagem, ela mesma muda de pasta,
  com o rascunho, as imagens coladas, o modelo, o esforço e o modo de permissão. Esc (ou `^n` de
  novo) fecha sem mudar nada. Fechar a última sessão com `F8` abre outra no projeto dela.
- `@` abre o menu de arquivos e pastas da pasta da sessão. Escolher uma pasta entra nela; escolher
  um arquivo completa o caminho. Sem `/` no texto, busca também pelo nome em todo o projeto
  (`git ls-files` num repositório).
- `ctrl+v` cola a imagem da área de transferência como `[Imagem #1]`; sem imagem, cola o texto.
  Arrastar um arquivo de imagem para o terminal também anexa. A imagem vai junto com a mensagem;
  apagar o marcador do texto tira a imagem. Imagens grandes são reduzidas antes do envio.
- Edição: `ctrl+a`/`ctrl+e` (começo e fim da linha), `ctrl+w` e `alt+backspace` (apaga a palavra),
  `ctrl+u`/`ctrl+k` (apaga até o começo ou o fim da linha), `ctrl+←`/`ctrl+→` (palavra a palavra).

**Avisos.** Quando uma sessão passa a esperar você (um pedido de permissão, uma pergunta do
Claude ou a trava de cobrança), o terminal toca o sino e o rtc toca o som de mensagem do tema do
sistema (`message-new-instant`). Se você não está olhando para ela (outra sessão aberta, ou a
janela sem foco), também sai uma notificação do sistema dizendo o que ela espera. Quando uma
sessão termina um turno e você não está olhando, sai uma notificação "terminou", com o som de
tarefa concluída (`complete`). No modo janela, um clique na notificação abre a sessão que avisou
e traz a janela do rtc para a frente. No Wayland, onde a janela não consegue se pôr na frente
sozinha, e no terminal, o clique só foca o rtc, sem trocar de sessão. O som sai pelo `canberra-gtk-play` (pacote
`gnome-session-canberra` no Ubuntu), 6 dB abaixo do volume do sistema, que fica como está; sem
ele, os avisos ficam calados. `--sem-som` tira só o som, e `--sem-avisos` desliga tudo.

Várias sessões rodam ao mesmo tempo: trocar de sessão não interrompe a outra, que continua
trabalhando e aparece com a roda girando na lista.

Uma sessão aberta em outro terminal (por exemplo, numa janela do tmux) abre **só para leitura**:
a conversa se atualiza sozinha e o cartão no chat diz em qual janela do tmux ela está. Para mandar
mensagens daqui, escolha **Assumir a sessão aqui** no cartão ou aperte `F6`. O outro terminal
continua aberto, e os dois passam a escrever no mesmo histórico. Sessões de outras pastas abrem
na pasta delas.

**Fechar e reabrir.** `^q` (ou o X da janela) fecha o rtc e os processos do Claude Code, mas não
esquece as sessões: na próxima abertura, ele reabre as que estavam abertas, na mesma ordem, com a
que estava ativa já ativa. A lista é guardada a cada mudança (sessão aberta, fechada, trocada ou
que recebeu a primeira mensagem), e por isso volta também depois de o computador desligar ou de o
rtc cair. Só a conversa volta: nenhum processo do Claude Code sobe e nada é enviado. O processo
abre na primeira mensagem, que passa pela trava de cobrança como em qualquer sessão aberta pela
lista. A sessão volta com o modelo, o esforço e o modo de permissão das sessões novas (`auto`),
também como as abertas pela lista. Até a primeira mensagem, o menu `/` e o seletor de modelo
mostram as listas da última conexão, guardadas em `~/.cache/rats/claude/catalogo.json` ou no cache da
conta (os
comandos próprios e as skills podem ser os do projeto dessa conexão), e o uso do plano na lateral
não aparece.

A sessão interrompida (`↯`) volta parada, e nada retoma o turno sozinho; a que está aberta em outro
terminal volta só para leitura. Ficam de fora a sessão nova que nunca recebeu mensagem, a fechada
com `F8` e a sessão cuja conversa ou pasta sumiu (um worktree removido, ou um disco que ainda não
montou); essa última continua na lista de sessões, de onde abre de novo. Sem nenhuma para reabrir,
o rtc abre uma sessão nova. Uma pasta na linha de comando não abre uma sessão a mais quando há
sessões para reabrir (o atalho do menu também passa uma): para trabalhar nela, `^n`.

Com duas janelas do rtc abertas, vale a lista da janela que mudou por último, e a segunda janela
reabre as mesmas sessões. A sessão parada que está na tela se atualiza quando outro processo
escreve nela. Antes de a primeira mensagem retomar uma sessão parada, o rtc confere no registro
do Claude Code se outro processo já está com ela (a outra janela, um terminal). Se está, a
mensagem volta para o prompt e a sessão fica só para leitura, como as abertas em outro terminal:
`F6` assume. A sessão que perdeu o processo do Claude Code faz a mesma conferência antes de
reconectar. A conferência não pega duas primeiras mensagens mandadas na mesma sessão, uma em cada
janela, no segundo que o Claude Code leva para se registrar, e a tela pode levar uns segundos para
mostrar o que a outra janela escreveu pouco antes. Ao fechar, o rtc espera os processos do Claude
Code saírem; reaberto nesse instante, ele pode trazer as sessões só para leitura, e o `F6` assume.

**Sessão parada há 30 minutos.** Cada sessão aberta tem um processo do Claude Code, de 100 a
250 MB. Quando uma sessão fica 30 minutos sem conversa com o processo, o rtc encerra o processo
dela e avisa no chat. A sessão continua aberta, com a conversa na tela, e a próxima mensagem abre
outro processo, que retoma a conversa pelo `--resume`. Essa mensagem passa pela trava de cobrança
e pela conferência de outro processo, como a da sessão que perdeu o processo. Uma mensagem mandada
enquanto o processo de antes sai espera por ele.

O processo fica enquanto houver:

- turno rodando, algo em segundo plano, um cartão ou um `/btw` esperando resposta, ou um worktree
  sendo criado;
- o Remote Control ligado, porque o processo é a ponte com o claude.ai;
- um `EnterWorktree` que deu certo, até um `ExitWorktree`: o processo trabalha numa pasta que o
  processo novo, aberto na pasta da sessão, não teria;
- um `/add-dir` ou um `/mcp` mandado pela sessão, até ela fechar ou abrir outro processo: as
  pastas a mais e os servidores ligados ou desligados só vivem no processo, e o `--resume` não os
  traz de volta;
- conversa que ainda não está gravada no disco (depois de um `/clear`, até a primeira mensagem),
  porque o `--resume` não a acharia;
- trabalho agendado pelo processo (um `/loop`, um `ScheduleWakeup` ou um `CronCreate`), que
  sairia junto com ele. A sessão fica com o processo até fechar ou abrir outro processo, mesmo
  depois de o agendamento acabar, porque o rtc não acompanha o fim dele. Um agendamento de um
  processo anterior (um `CronCreate` durável) não segura o processo;
- um `EnterPlanMode` ou `ExitPlanMode` que deu certo, ou um "Sim, e não perguntar de novo", até a
  próxima mensagem: o modo de permissão pode ter mudado, e o rtc só o conhece no começo de cada
  turno.

Ao soltar o processo, a sessão perde o `AUTORIZO`: se a conta ainda precisar dele, a próxima
mensagem mostra o cartão da trava de novo. Isso vale também para o uso extra: se o app sabe que o
plano está usando o uso extra, a sessão trava antes de a mensagem sair, mesmo com a conta
liberada. Até a próxima mensagem, o cabeçalho mostra `trava: confere na 1ª mensagem`, e ela é uma
sessão parada como as reabertas ao iniciar: na lista, não guarda lugar no topo do grupo, e o que
outro processo escrever nela (um `claude --resume` num terminal) aparece na tela antes de a
próxima mensagem retomá-la. O `^g` de outra sessão na mesma pasta não remove o worktree dela. As
permissões dadas só para a sessão não passam para o processo novo, e o processo novo abre na pasta
da sessão, mesmo que o Claude tenha feito um `cd` antes. Se o processo novo não abre, a mensagem
volta para o prompt. Com todas as sessões paradas, o uso do plano na lateral fica no último valor
até uma sessão conectar ou terminar um turno, como já era sem processo aberto.

**Ajuda.** `?` com o prompt vazio (ou na lista de sessões), `F1` com qualquer foco, ou um clique
no `? ajuda` do rodapé abrem o painel de ajuda no meio da tela, com todas as teclas, por onde
valem. Setas, `PgUp`/`PgDn` e a roda do mouse rolam; `esc`, `?`, `F1` ou um clique fora fecham.
Com texto no prompt, ou com a sugestão do Claude Code à vista nele, o `?` é só um caractere. No
GNOME Terminal, o `F1` abre a ajuda do próprio terminal; lá, use o `?`.

Teclas: `?`/`F1` ajuda · `^n` nova sessão (escolhe o projeto) · `^b` sessões · `^l` prompt · `F4` segundo plano · `F6` assume a sessão · `F8` fecha a sessão ·
`F2` modelo e esforço · `F3` modo de permissão (toda sessão abre em `auto`) · `F5` worktree da sessão nova · `^d` diff da sessão · `^g` remove o worktree depois do merge · `` ^` `` terminal · `F9` tema, com prévia · `esc` interrompe · `^q` sai.

## Cores

O tema padrão é o **rats Original** (`rats-original`), o tema oficial do ecossistema rats. Ele
não tem cópia das cores no rtc: a paleta e os papéis vêm da biblioteca `rats-theme`
(`rats-original.toml`, com as 26 cores oficiais). Os papéis do rtc caem nos papéis semânticos do
tema:

| Papel no rtc | rats Original |
|---|---|
| texto, fundo, superfícies | `foreground` (cream), `background` (charcoal), `surface` e `overlay` |
| seleção e linhas | `selection`; a trilha da rolagem é a `border` |
| realce (títulos, chips) | `primary_action` (olive) |
| o que está ativo (borda em foco, seta do prompt, teclas) | `focus` (mustard) |
| sucesso, erro, aviso, informação | `success` (sage), `error` (coral), `warning` (honey), `info` (sky) |
| marcadores de lista e barra das citações | `brand_accent` (rust), só em elementos gráficos |
| realce de sintaxe | a tabela `[syntax]` aprovada, a Rust Gold |
| markdown e matizes (environments, terminal embutido) | cores nomeadas da paleta: `bright_honey`, `orchid`, `sky`, `mint`, `coral`, `peach`, `honey`, `sage`, `rose`, `muted` |

Os papéis sem equivalente no `[ui]` do tema (markdown, andamento, matizes) são uma proposta de
mapeamento do rtc, e não uma decisão do tema oficial.

No Dracula, a paleta segue o tema oficial do Dracula para o VS Code, e cada cor diz uma coisa:

| Cor | Onde aparece |
|---|---|
| verde | o que deu certo: `✓` das ferramentas, das tarefas e das sessões que terminaram, servidor MCP conectado, worktree limpo, PR mergeado e CI que passou, trava liberada, linhas que entram no diff |
| vermelho | o que falhou: `✗`, `↯` das sessões interrompidas, cobrança travada, limite atingido, servidor MCP que falhou, CI que falhou, linhas que saem do diff |
| laranja | o que pede atenção: `!` de quem espera você, pedido de permissão, limite perto do fim, conflito do PR, negrito das respostas |
| amarelo | o que está rodando: pensando, tarefa em andamento, servidor conectando, CI rodando; itálico e citações das respostas |
| ciano | informação: avisos do app, ferramentas usadas, arquivos alterados no git, marcadores de lista, cabeçalho de trecho do diff, perguntas do Claude |
| rosa | o que está ativo: a borda do painel em foco, a seta do prompt, as teclas, os comandos `/`, a branch, o PR aberto e os links |
| roxo | títulos, o nome do Claude enquanto ele escreve, o chip `rtc`, os chips dos seletores de modelo e de pasta, e as barras de uso até 80% |

As barras de uso (contexto, sessão, semana e `/usage`) ficam laranja a partir de 80% e
vermelhas a partir de 95%. Nas paletas de fósforo âmbar, as mesmas marcas caem nos três tons do
fósforo.

O seletor do `F9` mostra os temas do rtc nesta ordem, e depois os seus. Os temas de fora (do Gruvbox ao Material) usam as cores
do repositório oficial de cada um, na variante escura padrão, e dão a cada papel da tabela acima a
cor que o próprio tema usa para aquilo (o erro e o aviso dos diagnósticos, o verde e o vermelho do
diff). Os e-ink, que têm variantes claras, ficam explicados logo abaixo da tabela:

| `--fosforo` | Tema | Realce (títulos) | Ativo (borda, teclas) |
|---|---|---|---|
| `rats-original` | [rats Original](https://github.com/Rats-Software-Nest/rats-theme) (padrão) | oliva | mostarda |
| `dracula` | [Dracula](https://draculatheme.com) | roxo | rosa |
| `gruvbox` | [Gruvbox](https://github.com/morhetz/gruvbox) escuro, contraste médio | roxo | aqua |
| `everforest` | [Everforest](https://github.com/sainnhe/everforest) escuro, contraste médio | verde | roxo |
| `catppuccin` | [Catppuccin](https://catppuccin.com) Mocha | mauve | rosa |
| `kanagawa` | [Kanagawa](https://github.com/rebelot/kanagawa.nvim) Wave | violeta | rosa |
| `osaka` | [Solarized Osaka](https://github.com/craftzdog/solarized-osaka.nvim) | azul | magenta |
| `nightfox` | [Nightfox](https://github.com/EdenEast/nightfox.nvim) | azul | rosa |
| `material` | [Material](https://github.com/marko-cerovac/material.nvim) Oceanic | roxo | verde-água (`accent`) |
| `eink-grafite`, `eink-papel` | e-ink em cinzas quentes, escuro e claro | a tinta forte | a tinta |
| `eink-gruvbox`, `eink-gruvbox-claro` | e-ink sobre o Gruvbox escuro e o claro | a tinta forte | a tinta |
| `eink-everforest`, `eink-everforest-claro` | e-ink sobre o Everforest escuro e o claro | a tinta forte | a tinta |
| `eink-dracula`, `eink-dracula-claro` | e-ink sobre o Dracula escuro e sobre o Alucard, a variante clara dele | a tinta forte | a tinta |
| `orbital` | grafite neutro e frio, inspirado num terminal de console | o texto forte | o texto |
| `ambar`, `laranja`, `ambar-claro` | fósforo âmbar | o tom mais claro | o tom mais claro |

Nos temas de fora, o aviso fica no amarelo dos diagnósticos de cada um e o que está rodando, no
laranja: o inverso do Dracula. O Kanagawa é a exceção, porque o aviso do tema já é laranja
(`roninYellow`), e lá o que roda fica no amarelo. Os temas sem algum tom põem
o papel na cor vizinha: o Gruvbox, sem rosa, deixa o realce no roxo, e o Everforest, com o verde
no realce, deixa o que deu certo no aqua.

Os temas e-ink, desenhados no rtc, imitam uma tela de tinta eletrônica, com quatro claros
(`eink-papel`, `eink-gruvbox-claro`, `eink-everforest-claro` e `eink-dracula-claro`) e quatro
escuros. Neles há uma
superfície só: os painéis, as barras e a conversa ficam no mesmo fundo, e só as linhas os
separam. A tinta é fosca, sem preto nem branco puros, e um cinza de destaque marca a sessão
escolhida, a sua mensagem e as teclas (a linha em foco das listas fica na cor das linhas, no
`orbital`, de linhas claras, num cinza escuro, e no `eink-dracula`, num tom mais escuro que as
linhas dele). O
que está rodando fica num cinza médio. A cor fica só no que pede destaque (o diff, o que deu certo,
o erro, o aviso, os links e o realce de sintaxe), em tons apagados. O `grafite` e o `papel` partem
de cinzas quentes; os do Gruvbox e do Everforest tiram o fundo, as linhas e a tinta da
especificação desses temas, e as cores de destaque saem das deles, misturadas com o cinza do tema.
O Everforest não tem todos os tons de que o e-ink precisa, e os dele ganharam três feitos no rtc:
a tinta forte do escuro e do claro e o cinza médio do claro. O `eink-papel` é cor de pedra
(`#C9C7C0`): o primeiro tom, `#E3E1DB`, ficou claro demais na tela. O `eink-dracula` tem o fundo
e o cinza de destaque do Dracula, e o `eink-dracula-claro`, o bege do Alucard (a variante clara do
Dracula), escurecido como o do papel (`#C2BDAB`). As linhas e a tinta dos dois foram feitas no rtc,
e as cores de destaque saem das de cada um: apagadas no escuro, e escurecidas no claro, para se
lerem no fundo mais escuro.

O `orbital`, desenhado no rtc, segue o jeito dos e-ink (uma superfície só, linhas separando os
painéis, cor só no destaque, em tons apagados e frios) num grafite neutro inspirado num terminal
de console, com mais destaque: as linhas e o texto secundário são claros, e quase tudo fica no
mesmo tom claro sobre o fundo escuro (`#18191A`).

Os blocos de código das respostas têm realce de sintaxe (pelas gramáticas do `syntect`, as do
Sublime Text), também nas cores do tema: palavras-chave, textos, números, comentários, funções e
tipos ganham as cores que cada tema dá a eles. No Dracula: palavras-chave em rosa, textos em
amarelo, números e constantes em roxo, comentários no cinza-azulado, funções em verde e tipos (com
o `fn`, o `let` e o `def`, como nos temas do Sublime) em ciano. Um bloco sem linguagem, ou numa
linguagem que o `syntect` não conhece, fica numa cor só. O comando de várias linhas do Bash, no
cartão das ferramentas, sai nas mesmas cores, com o `$` só na primeira linha. O corpo de um
heredoc ganha a linguagem do arquivo para onde vai (`cat > x.sql <<'EOF'`) ou do programa que o lê
(`psql`, `python3`, `node`); sem nenhum dos dois, ele fica na cor dos textos. Os diagramas do Mermaid também saem nas
cores da paleta.

### Escolher o tema

O `F9` abre o seletor de tema no meio da tela, com o destaque no tema em uso (o `✔`). Andar pela
lista (setas, `PgUp`/`PgDn`, `Home`/`End` ou a roda do mouse) já é uma prévia: a tela inteira
muda para o tema em destaque. O Enter, ou um clique num tema, fica com ele e o guarda no
`~/.config/rats/claude/tema.json`, e as próximas aberturas já começam nele. O `esc`, o `F9` de novo ou um
clique fora da caixa voltam ao tema de antes, sem guardar nada. O `--fosforo` vale só para a
abertura em que vem, sem guardar. No modo janela, a borda fina fora da grade só muda no Enter.

### Temas seus

Cada arquivo `.json` da pasta `~/.config/rats/claude/temas/` é um tema, e o nome do arquivo, sem o
`.json`, é o nome dele no `--fosforo`. O seletor relê a pasta toda vez que abre: um tema novo ou
editado aparece sem recompilar e sem reabrir o rtc. O jeito mais curto é herdar de um tema do rtc
e trocar só algumas cores:

```json
{
  "nome": "Papel com erro vinho",
  "herda": "eink-papel",
  "cores": { "erro": "#7A3040", "menos": "#7A3040" }
}
```

Um arquivo com o nome de um tema do rtc toma o lugar dele, na mesma posição da lista. É o jeito
de ajustar um tema do rtc sem recompilar: um `orbital.json` com `"herda": "orbital"` e só as cores
que você quer mudar. Sem `nome`, ele continua com o nome do tema do rtc, e o seletor o marca como
`arquivo`. Para voltar ao tema do rtc, apague o arquivo. Se o arquivo tiver defeito, vale o tema do
rtc, e o defeito aparece no seletor.

- `nome` (opcional) é o que o seletor mostra; sem ele, vale o nome do arquivo, que só pode ter
  letras, números, `-` e `_`.
- `herda` (opcional) é o nome de um tema do rtc. Ele herda sempre o tema como o rtc o traz, mesmo
  que um arquivo seu tome o lugar dele. Sem `herda`, o `cores` traz todos os papéis.
- `cores` dá a cor de cada papel, em `#RRGGBB`. Os papéis são os da tabela acima e os da base:
  `fg`, `brilho`, `apagado`, `fundo`, `superficie`, `superficie2`, `linha`, `selecao` (o fundo da
  linha em foco das listas; opcional, e sem ela vale a `linha`, menos ao herdar do `orbital` ou do
  `eink-dracula`, que têm uma seleção própria), `trilho`, `escuro`,
  `sucesso`, `erro`, `aviso`, `info`, `acento`, `andamento`, `mais`, `menos`, `negrito`,
  `italico`, `link`, `citacao`, `marcador`, `sintaxe_chave`, `sintaxe_cadeia`,
  `sintaxe_numero`, `sintaxe_comentario`, `sintaxe_funcao` e `sintaxe_tipo`.
- `matizes` (opcional) dá as cores das marcas dos environments e do terminal embutido:
  `vermelho`, `laranja`, `amarelo`, `verde`, `azul`, `ciano`, `rosa`, `roxo` e `cinza`. Com
  `herda`, eles vêm do tema herdado, e o arquivo troca só os que der. Sem matizes herdados (sem
  `herda`, ou herdando de um fósforo âmbar), ou vêm todos, ou nenhum, e aí o terminal fica de uma
  cor só, como nos fósforos.

Um arquivo com defeito (JSON quebrado, cor fora do `#RRGGBB`, papel desconhecido ou faltando)
não derruba nada: o seletor o mostra embaixo da lista, com o motivo (com mais de 4, os três
primeiros e quantos faltam). Se o tema guardado some ou estraga, o rtc abre no rats Original.

## Trava de cobrança

O rtc só conversa com o Claude pela sua assinatura. Qualquer caminho que gere cobrança
fora dela trava a sessão, e nada é enviado ao modelo até você autorizar digitando `AUTORIZO` no
cartão que aparece no chat. A autorização vale só para aquela sessão, até fechar o app ou até a
sessão soltar o processo por ficar parada 30 minutos, e nunca é gravada.

O que trava:

- **Chave de API** (`ANTHROPIC_API_KEY`, `apiKeyHelper` ou chave do Console), venha do ambiente
  ou de qualquer `settings.json`.
- **Provedor de nuvem** (Bedrock, Vertex, Foundry).
- **Sessão sem assinatura**, ou sem como confirmar a conta (na dúvida, trava).
- **Modo rápido**, que é cobrado como uso extra.
- **Uso extra durante o turno:** se o plano estoura e o uso extra pago entra, o turno é
  interrompido na hora.

A checagem da conta acontece logo depois de conectar (na resposta do `initialize`), antes da
primeira mensagem, e é refeita a cada sessão aberta ou retomada. O cabeçalho mostra o estado
(`trava: só assinatura · …` ou `COBRANÇA TRAVADA`).

Uma sessão antiga aberta pela lista só mostra a conversa: o processo do Claude Code (uns 200 MB)
abre quando você manda a primeira mensagem, e a checagem acontece nessa hora, antes de a mensagem
sair (`trava: confere na 1ª mensagem` até lá). O mesmo vale para um `/btw`, que também passa
pelo modelo, e para toda sessão sem processo: a que soltou o processo por ficar parada, a que
perdeu a conexão e a que não conseguiu abrir um. O cabeçalho delas mostra `trava: confere na 1ª
mensagem`, mesmo que a última conferência tenha travado, porque a próxima mensagem abre um
processo e confere a conta de novo antes de sair. A exceção é a sessão que perdeu a conexão com o
`AUTORIZO`, que mostra `cobrança extra autorizada`: a autorização dela continua valendo.

Limite do que um app consegue garantir: a requisição que cruza o limite do plano pode ser cobrada
como uso extra antes de o aviso chegar. O mesmo vale para a sugestão do próximo pedido (veja as
teclas do prompt), que o Claude Code pede ao modelo sozinho depois de cada turno, fora de qualquer
turno, e que a trava não vê. O próprio Claude Code não a pede quando o limite do plano está perto
do fim ou já estourou, quando o uso extra está em uso ou quando o turno foi cobrado do uso extra,
e o RBC tira do ambiente dele a variável `CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION`, que furaria
isso. Mas ele não olha a credencial: se uma chave de API passa a valer no meio de uma sessão, a
camada 2 interrompe o turno, e a sugestão desse turno ainda pode sair, cobrada na chave. E o RBC
só tira a variável do ambiente do processo: posta no `env` de um `settings.json` do Claude Code,
ela vale do mesmo jeito. Para não ter sugestões, desligue-as no `/config` do Claude Code (a opção
`promptSuggestionEnabled`), ou exporte `CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION=0` no ambiente em
que o rtc abre (o atalho do menu não lê o que o shell exporta). Para garantia total, deixe o
**uso extra desligado** nas configurações da sua conta em claude.ai.

## Código

- `src/lib.rs`: a lógica sem interface, testável sem terminal e sem rede (`ajuda`, `modelo`, `cobranca`,
  `sessoes`, `registro`, `historico`, `preferencias`, `arquivos`, `anexos`, `avisos`, `largura`,
  `tema`, `projetos`, `environments`, `worktree`, `diff`, `pr`, `link_sessao`, `imagens`,
  `mermaid`, `realce`, `terminal`, `memoria`, `contas`).
- `src/agente.rs`: o processo do `claude`, o protocolo stream-json, o canal de controle e as
  camadas 2 e 3 da trava.
- `src/app/`: o estado do app (`mod.rs`), o teclado e o mouse (`teclas.rs`), a tela (`desenho.rs`),
  a conversa e os cartões (`conversa.rs`), o markdown (`markdown.rs`), o campo de texto
  (`editor.rs`), a reserva das imagens na conversa (`imagem.rs`), a fila dos diagramas
  (`diagramas.rs`), os painéis de diff (`painel_diff.rs`) e do terminal (`painel_terminal.rs`) e a
  caixa do environment novo (`environment_novo.rs`) e a tela de contas (`contas.rs`).
- `src/janela.rs` e `src/janela_imagens.rs`: o modo janela e o pós-processador que cola as
  imagens por cima do texto na GPU (só com a feature `janela`).

## Testes

```sh
cargo test
```

Os testes da lógica não usam rede nem o CLI. Os do app e do agente rodam o protocolo de verdade
contra um Claude Code de mentira (um script em shell que segue um roteiro e anota o que recebeu).
