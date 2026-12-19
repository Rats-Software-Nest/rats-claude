#!/bin/sh
# Lança a versão nova: calcula o número pelo que está em ``Não lançado`` no ``CHANGELOG.md``,
# prepara a versão num PR que ele mesmo abre e mergeia, avança a ``main`` até o merge, põe nele a
# tag ``vX.Y.Z`` e publica a release no GitHub, com as notas da versão e o binário para Linux
# compilado aqui.
#
# Uso: sh scripts/lancar-versao.sh [--ensaio]
#   --ensaio: calcula, prepara, testa, compila e empacota, mas não faz commit nem manda nada ao
#   GitHub. O que ele muda no worktree volta ao que era no fim.
#
# O número sai das subseções de ``Não lançado``, a partir da versão do ``Cargo.toml``:
# ``Mudanças incompatíveis`` sobe o X (enquanto o X é 0, sobe o Y, como no Cargo), ``Novidades``
# sobe o Y e ``Correções`` sobe o Z. O ``tests/changelog.rs`` confere que ``Não lançado`` só tem
# essas três, nessa ordem, e que todo item está numa delas.
#
# Roda num worktree com o HEAD na ``origin/develop``, sem nada fora de commit. Pela regra dos
# worktrees, a pasta do clone não roda build, e o script recusa rodar nela.
#
# Pode rodar de novo depois de uma falha no meio. Se o PR da versão já foi mergeado, a
# ``origin/develop`` já tem o número novo e ``Não lançado`` vazio, e o script lança a versão do
# ``Cargo.toml``. Se a tag já existe, a retomada sai do commit dela, e não da ``origin/develop``,
# que pode ter andado com outro PR nesse meio-tempo. A ``main`` que já avançou e a tag que já foi
# ao GitHub passam direto, e a release que ficou como rascunho (o ``gh`` cria o rascunho, sobe os
# arquivos e só então publica) recebe os arquivos de novo e é publicada. A release publicada para
# o script logo no começo.
set -eu

# As compilações do ecossistema rats usam pelo menos cinco jobs (ou o que vier no ambiente).
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-5}"

ensaio=0
while [ $# -gt 0 ]; do
  case $1 in
    --ensaio) ensaio=1; shift ;;
    *)
      echo "Argumento desconhecido: $1 (uso: sh scripts/lancar-versao.sh [--ensaio])" >&2
      exit 1
      ;;
  esac
done

falha() {
  echo "$1" >&2
  exit 1
}

raiz=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$raiz"

# No clone original, a pasta do ``.git`` e a comum são a mesma; num worktree, a dele fica dentro
# da comum, em ``worktrees/``.
dir_git=$(cd "$(git rev-parse --git-dir)" && pwd -P)
dir_comum=$(cd "$(git rev-parse --git-common-dir)" && pwd -P)
[ "$dir_git" != "$dir_comum" ] || falha "Esta é a pasta do clone, que não roda build. Rode num worktree com o HEAD na origin/develop."

[ -z "$(git status --porcelain)" ] || falha "O worktree tem mudança fora de commit. A release sai só do que está num commit do remoto."

git fetch --quiet --tags origin
commit=$(git rev-parse HEAD)

versao=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
echo "$versao" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' || falha "A versão do Cargo.toml não é X.Y.Z: '$versao'"

# As notas da release são a seção da versão no ``CHANGELOG.md``, do cabeçalho até o próximo
# ``## ``. O ``index``, e não uma regex, porque os pontos da versão casariam com qualquer letra.
notas_de() {
  awk -v cab="$1" '
    index($0, "## ") == 1 { dentro = (index($0, cab) == 1); next }
    dentro { print }
  ' CHANGELOG.md
}

# O commit da ``origin/develop`` que pôs a versão de agora na linha do pacote no ``Cargo.toml``
# (a que começa a linha, e não a de uma dependência): o que a preparou. A ``fusao_da_versao`` é o
# merge dele na ``develop``. Sem tag, a versão sai de um dos dois: do merge, quando a ``main`` já
# foi até ele, e do que a preparou, quando a ``develop`` andou durante o merge.
versao_re=$(printf '%s' "$versao" | sed 's/\./\\./g')
da_versao=$(git log -1 --format=%H -G"^version = \"$versao_re\"\$" origin/develop -- Cargo.toml)
fusao_da_versao=$da_versao
if [ -n "$da_versao" ] && ! git rev-list --first-parent origin/develop | grep -qx "$da_versao"; then
  fusao_da_versao=$(git rev-list --first-parent --ancestry-path "$da_versao..origin/develop" | tail -n 1)
fi
retomada=$da_versao
if [ -n "$da_versao" ] && git rev-parse -q --verify refs/remotes/origin/main >/dev/null &&
  ! git merge-base --is-ancestor origin/main "$da_versao"; then
  retomada=$fusao_da_versao
fi

# O ``gh`` é conferido antes de tudo, e não só no fim: o PR da versão, a ``main`` e a tag vão ao
# GitHub antes da release, e um ``gh`` sem login deixaria tudo isso publicado sem a release. O
# login conferido é só o do github.com, para um token vencido de outro servidor não travar o
# script.
gh auth status --hostname github.com >/dev/null 2>&1 || falha "O gh não tem login no github.com. Rode antes: gh auth login"
gh repo view --json nameWithOwner >/dev/null || falha "O gh não acha o repositório do remoto origin."

preparada=0
if notas_de "## Não lançado" | grep -q '[^[:space:]]'; then
  [ "$commit" = "$(git rev-parse origin/develop)" ] || falha "O HEAD não está na origin/develop. Rode antes: git switch --detach origin/develop"
  # A versão de agora precisa já ter saído: senão o número novo sairia dela, e ela nunca teria
  # tag nem release. Isso acontece quando o PR da versão foi mergeado e o resto falhou.
  if ! git rev-parse -q --verify "refs/tags/v$versao" >/dev/null; then
    [ -n "$retomada" ] || falha "A $versao do Cargo.toml está na develop sem tag, e o script não achou o commit que a preparou."
    falha "A $versao do Cargo.toml está na develop sem tag. Lance-a antes: git switch --detach $retomada && sh scripts/lancar-versao.sh"
  fi
  # A tag só nesta máquina, ou a release que ficou em rascunho, também é versão que não saiu.
  git ls-remote --exit-code --tags origin "refs/tags/v$versao" >/dev/null &&
    [ "$(gh release view "v$versao" --json isDraft --jq .isDraft 2>/dev/null)" = false ] ||
    falha "A v$versao não saiu por inteiro: a tag não está no remoto, ou a release dela não foi publicada. A retomada sai da tag: git switch --detach v$versao && sh scripts/lancar-versao.sh"
  # O teste confere o formato de ``Não lançado`` (os tipos, a ordem, os itens soltos) antes de o
  # número sair dele.
  cargo test --locked --quiet --test changelog

  # Os tipos dos itens, um por linha.
  tipos=$(awk '
    index($0, "## ") == 1 { dentro = ($0 == "## Não lançado"); tipo = ""; next }
    !dentro { next }
    index($0, "### ") == 1 { tipo = substr($0, 5); next }
    /^- / { print tipo }
  ' CHANGELOG.md | sort -u)
  tem() { printf '%s\n' "$tipos" | grep -qx "$1"; }

  x=${versao%%.*}
  resto=${versao#*.}
  y=${resto%%.*}
  z=${resto#*.}
  if tem "Mudanças incompatíveis" && [ "$x" -gt 0 ]; then
    nova=$((x + 1)).0.0
  elif tem "Mudanças incompatíveis" || tem Novidades; then
    nova=$x.$((y + 1)).0
  elif tem Correções; then
    nova=$x.$y.$((z + 1))
  else
    falha "A seção 'Não lançado' do CHANGELOG.md tem texto, mas nenhum item ('- ')."
  fi
  ! git rev-parse -q --verify "refs/tags/v$nova" >/dev/null || falha "A tag v$nova já existe, mas a develop está na $versao."
  ramo=versao-$nova
  # O ``--exit-code`` sai com 2 quando não acha a branch; outro erro (a rede, o login) para aqui.
  estado_ramo=0
  git ls-remote --exit-code origin "refs/heads/$ramo" >/dev/null || estado_ramo=$?
  [ "$estado_ramo" = 0 ] || [ "$estado_ramo" = 2 ] || falha "O git não conseguiu ver as branches do remoto."
  if [ "$estado_ramo" = 0 ]; then
    falha "A branch $ramo já está no remoto, de uma tentativa anterior. Se o PR dela foi mergeado, rode de novo a partir da origin/develop; se não, feche o PR, apague a branch do remoto e rode de novo."
  fi

  echo "== Prepara a versão $nova (era $versao)"
  # O que o script muda volta ao que era se ele parar antes do commit, e sempre no ensaio: assim
  # a próxima rodada não esbarra na mudança fora de commit. O ``dash`` não roda o ``EXIT`` num
  # Ctrl-C, e o ``exit`` do sinal o faz rodar.
  trap 'git checkout --quiet -- Cargo.toml Cargo.lock CHANGELOG.md; rm -f Cargo.toml.novo CHANGELOG.md.novo' EXIT
  trap 'exit 130' INT TERM HUP
  # Só a primeira, que é a do pacote, como a leitura da versão lá em cima.
  awk -v de="version = \"$versao\"" -v para="version = \"$nova\"" '
    !trocou && $0 == de { print para; trocou = 1; next }
    { print }
  ' Cargo.toml > Cargo.toml.novo
  mv Cargo.toml.novo Cargo.toml
  cargo update --quiet --workspace --offline
  data=$(date +%d/%m/%Y)
  awk -v cab="## $nova — $data" '{ print } $0 == "## Não lançado" { print ""; print cab }' CHANGELOG.md > CHANGELOG.md.novo
  mv CHANGELOG.md.novo CHANGELOG.md
  versao=$nova
  preparada=1
fi
tag=v$versao

# Depois do ``fetch --tags``, uma tag do remoto também está aqui. A tag que já existe é de uma
# tentativa que falhou no meio, e a retomada sai do commit dela.
if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
  da_tag=$(git rev-parse "$tag^{commit}")
  [ "$commit" = "$da_tag" ] || falha "Não há nada em 'Não lançado' para lançar, e a tag $tag já existe, no commit $da_tag. Se a release dela ficou pela metade, a retomada sai da tag: git switch --detach $tag"
elif [ "$commit" != "$(git rev-parse origin/develop)" ]; then
  # Sem tag, a versão sai da ``origin/develop`` ou, quando o lançamento falhou depois do merge e a
  # ``develop`` andou, do commit que a preparou.
  [ "$preparada" = 0 ] && { [ "$commit" = "$da_versao" ] || [ "$commit" = "$fusao_da_versao" ]; } ||
    falha "O HEAD não está na origin/develop nem no commit que preparou a $versao. Rode antes: git switch --detach ${retomada:-origin/develop}"
fi
if git rev-parse -q --verify refs/remotes/origin/main >/dev/null; then
  git merge-base --is-ancestor origin/main "$commit" || falha "A origin/main tem commit que a develop não tem. A main só avança em fast-forward."
fi

# Só o "release not found" quer dizer que a release não existe; qualquer outro erro para aqui. O
# ``case`` acha a frase mesmo com um aviso do ``gh`` em outra linha.
rascunho=0
if estado=$(gh release view "$tag" --json isDraft --jq .isDraft 2>&1); then
  [ "$estado" = true ] || falha "A release $tag já existe, e não há nada em 'Não lançado' para lançar."
  rascunho=1
else
  case $estado in
    *"release not found"*) ;;
    *) falha "O gh não conseguiu ver a release $tag: $estado" ;;
  esac
fi

notas=$(notas_de "## $versao — ")
[ -n "$(printf '%s' "$notas" | tr -d '[:space:]')" ] || falha "O CHANGELOG.md não tem a seção '## $versao — <data>', ou ela está vazia."
# O que está em ``Não lançado`` também vai no binário, mas não nas notas: falta passar para a
# versão.
if notas_de "## Não lançado" | grep -q '[^[:space:]]'; then
  falha "A seção 'Não lançado' do CHANGELOG.md tem itens que entrariam no binário sem aparecer nas notas da $tag."
fi

# Com e sem a feature ``janela``, como pede todo PR: o binário da release leva o modo janela.
echo "== Testes"
cargo test --locked --quiet
cargo test --locked --quiet --features janela
echo "== Binário (release, com a feature janela)"
cargo build --release --locked --features janela
alvo=${CARGO_TARGET_DIR:-target}
binario=$alvo/release/rtc
[ "$("$binario" --version)" = "rtc $versao" ] || falha "O binário compilado não diz a versão $versao."

# O pacote leva o que o ``scripts/instalar-atalho.sh`` precisa para pôr o atalho no menu.
arquitetura=$(uname -m)
pacote=rtc-$versao-$arquitetura-linux
saida=$alvo/lancamento
rm -rf "$saida"
mkdir -p "$saida/$pacote/scripts" "$saida/$pacote/desktop" "$saida/$pacote/assets"
cp "$binario" "$saida/$pacote/"
cp README.md CHANGELOG.md "$saida/$pacote/"
cp scripts/instalar-atalho.sh "$saida/$pacote/scripts/"
cp desktop/rtc.desktop "$saida/$pacote/desktop/"
cp assets/rtc.svg "$saida/$pacote/assets/"
tar -C "$saida" -czf "$saida/$pacote.tar.gz" "$pacote"
(cd "$saida" && sha256sum "$pacote.tar.gz" > "$pacote.tar.gz.sha256")

# O binário usa a glibc da máquina que compilou, e não roda com uma mais velha: as notas dizem
# qual foi, para quem instala saber antes de baixar.
glibc=$(getconf GNU_LIBC_VERSION 2>/dev/null | sed 's/^glibc //') || glibc=""
sistema=$( (. /etc/os-release && printf '%s' "$PRETTY_NAME") 2>/dev/null) || sistema=""
{
  printf '%s\n' "$notas"
  if [ -n "$glibc" ]; then
    printf '\n---\n\nO binário (%s) foi compilado%s com a glibc %s e roda com ela ou uma mais nova.\n' \
      "$arquitetura" "${sistema:+ no $sistema}" "$glibc"
  fi
} > "$saida/notas.md"

if [ "$ensaio" = 1 ]; then
  if [ "$preparada" = 1 ]; then
    echo "Ensaio: a $tag sairia do merge do PR que prepara a versão, sobre o commit $commit, com:"
  else
    echo "Ensaio: a $tag sairia do commit $commit, com:"
  fi
  ls -l "$saida/$pacote.tar.gz" "$saida/$pacote.tar.gz.sha256" "$saida/notas.md"
  exit 0
fi

# O PR da versão só vai ao GitHub depois dos testes e do binário, que rodaram no que ele leva:
# uma falha antes daqui não deixa na ``develop`` uma versão sem tag.
if [ "$preparada" = 1 ]; then
  echo "== PR da versão $versao"
  git commit --quiet -am "Prepara a versão $versao"
  # Até o push, uma falha volta o HEAD à ``origin/develop``, de onde a próxima rodada sai.
  trap 'git switch --quiet --detach '"$commit" EXIT
  preparo=$(git rev-parse HEAD)
  git push --quiet origin "HEAD:refs/heads/$ramo"
  trap - EXIT INT TERM HUP
  corpo=$(printf '## O que muda\n\nPassa a versão para %s, com estas notas:\n\n%s\n\n## Testes\n\nO `cargo test`, com e sem `--features janela`, e o build de release passaram antes do commit, no `scripts/lancar-versao.sh`.\n\nPR aberto e mergeado pelo `scripts/lancar-versao.sh`.\n' \
    "$versao" "$notas")
  criado=$(gh pr create --base develop --head "$ramo" --title "Prepara a versão $versao" --body "$corpo")
  pr=$(printf '%s\n' "$criado" | grep -Eo 'https://[^[:space:]]*/pull/[0-9]+' | head -n 1)
  [ -n "$pr" ] || falha "O gh não disse o endereço do PR da branch $ramo, que ficou no remoto: $criado"
  # A ``develop`` que andou depois do ``fetch`` levaria ao merge um código que não foi testado.
  git fetch --quiet origin
  [ "$(git rev-parse origin/develop)" = "$commit" ] ||
    falha "A develop recebeu outro commit durante o lançamento, e o $pr ficou aberto. Feche o PR, apague a branch $ramo do remoto e rode de novo a partir da origin/develop."
  # O GitHub calcula em segundo plano se o PR recém-aberto pode ser mergeado, e o primeiro
  # ``gh pr merge`` pode chegar antes.
  tentativas=0
  until gh pr merge "$pr" --merge --subject "Prepara a versão $versao"; do
    tentativas=$((tentativas + 1))
    [ "$tentativas" -lt 5 ] || falha "O gh não conseguiu mergear o $pr. Mergeie e rode de novo a partir da origin/develop."
    sleep 5
  done
  commit=$(gh pr view "$pr" --json mergeCommit --jq .mergeCommit.oid)
  [ -n "$commit" ] || falha "O gh não diz o commit do merge do $pr."
  git fetch --quiet origin
  # O merge leva o mesmo código que foi testado, a não ser que a ``develop`` ande entre a
  # conferência e o merge. Aí a versão sai do commit que a preparou, que foi o testado.
  if [ "$(git rev-parse "$commit^{tree}")" != "$(git rev-parse "$preparo^{tree}")" ]; then
    falha "A develop recebeu outro commit entre a conferência e o merge do $pr. A $versao está na develop sem tag. Lance-a do commit que a preparou: git switch --detach $preparo && sh scripts/lancar-versao.sh"
  fi
  git switch --quiet --detach "$commit"
fi

echo "== main e tag $tag no commit $commit"
# Sem ``--force``: o push recusa o que não for fast-forward.
git push origin "$commit:refs/heads/main"
git rev-parse -q --verify "refs/tags/$tag" >/dev/null || git tag -a "$tag" -m "rtc $versao" "$commit"
git push origin "refs/tags/$tag"

echo "== Release $tag"
if [ "$rascunho" = 1 ]; then
  gh release upload "$tag" --clobber "$saida/$pacote.tar.gz" "$saida/$pacote.tar.gz.sha256"
  gh release edit "$tag" --title "rtc $versao" --notes-file "$saida/notas.md" --draft=false
else
  gh release create "$tag" --verify-tag --title "rtc $versao" --notes-file "$saida/notas.md" \
    "$saida/$pacote.tar.gz" "$saida/$pacote.tar.gz.sha256"
fi
