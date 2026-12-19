#!/bin/sh
# Instala o ícone e o atalho do rtc no menu de aplicativos do GNOME,
# só para este usuário (~/.local/share). Não mexe na área de trabalho.
#
# Uso: sh scripts/instalar-atalho.sh [--terminal] [pasta-inicial]
#   pasta-inicial: onde o rtc abre sempre. Sem ela, o rtc começa na pasta pessoal e vai para o
#   último projeto usado (na primeira vez, fica na pessoal).
#   --terminal: abre o rtc dentro do GNOME Terminal, como antes do modo janela (para quem não tem
#   GPU que o modo janela use, ou prefere o terminal).
#
# Sem --terminal, o atalho abre o rtc no modo janela (`rtc --janela`), sem terminal. Ele
# roda o comando `rtc` instalado com a feature janela:
# `cargo install --locked --path . --features janela`.
set -eu

modo=janela
while [ $# -gt 0 ]; do
  case $1 in
    --terminal) modo=terminal; shift ;;
    --) shift; break ;;
    -?*)
      echo "Opção desconhecida: $1 (uso: sh scripts/instalar-atalho.sh [--terminal] [pasta-inicial])" >&2
      exit 1
      ;;
    *) break ;;
  esac
done
if [ $# -gt 1 ]; then
  echo "Argumento a mais: $2 (uso: sh scripts/instalar-atalho.sh [--terminal] [pasta-inicial])" >&2
  exit 1
fi

raiz=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
dados=${XDG_DATA_HOME:-$HOME/.local/share}
quebra='
'

# Sem pasta-inicial, o atalho não passa pasta nenhuma: o rtc começa na pasta pessoal (a linha
# Path= do atalho, para não depender de onde o lançador está), e o rtc aberto ali vai para o
# último projeto usado.
# Com ela, a pasta vira caminho absoluto: o atalho roda a partir da pasta pessoal, onde um caminho
# relativo apontaria para outro lugar. Pasta que não existe para aqui, e não na hora de abrir.
# O ./ na frente de um caminho relativo impede que uma pasta chamada - vire o "cd -" (voltar à
# pasta anterior). O x depois do pwd segura no lugar uma quebra de linha no fim do nome, que o $()
# cortaria calado; ela fica para a checagem de quebra de linha logo abaixo.
pasta=""
if [ $# -gt 0 ]; then
  pedida=$1
  case $pedida in
    /*) alvo=$pedida ;;
    *) alvo=./$pedida ;;
  esac
  if ! pasta=$(CDPATH= cd -- "$alvo" 2>/dev/null && pwd && echo x); then
    echo "A pasta não existe ou não pode ser aberta: $pedida" >&2
    exit 1
  fi
  pasta=${pasta%"$quebra"x}
fi

# O comando também vira caminho absoluto: o command -v devolve um caminho relativo quando o PATH
# tem uma entrada relativa.
comando=$(command -v rtc || true)
[ -n "$comando" ] || comando="$HOME/.cargo/bin/rtc"
case $comando in
  /*) ;;
  *) comando=$(pwd)/$comando ;;
esac
if [ ! -x "$comando" ]; then
  echo "rtc não está instalado. Rode antes: cargo install --locked --path <pasta do clone> --features janela" >&2
  exit 1
fi
# O modo janela só existe com a feature janela. Sem ela, o --janela dá erro e o atalho abriria e
# fecharia sem mostrar nada. O --help depois do --janela sai sem abrir janela.
if [ "$modo" = janela ] && ! "$comando" --janela --help >/dev/null 2>&1; then
  echo "O rtc instalado não tem o modo janela. Rode antes: cargo install --locked --path <pasta do clone> --features janela" >&2
  echo "Ou instale o atalho no terminal: sh scripts/instalar-atalho.sh --terminal" >&2
  exit 1
fi
if [ "$modo" = terminal ] && ! command -v gnome-terminal >/dev/null; then
  echo "O --terminal abre o rtc no GNOME Terminal, que não está instalado." >&2
  exit 1
fi
# A pasta em que o rtc começa: a pedida ou, sem ela, a pessoal.
trabalho=${pasta:-$HOME}

# Uma quebra de linha no caminho cortaria a linha Exec= do atalho em duas.
for caminho in "$pasta" "$comando" "$trabalho"; do
  case $caminho in
    *"$quebra"*)
      echo "O caminho tem quebra de linha e não cabe num atalho: $caminho" >&2
      exit 1
      ;;
  esac
done

# Um argumento entre aspas na linha Exec=, pelas regras do formato .desktop: dentro das aspas,
# \ " ` e $ ganham uma barra invertida; % vira %% (senão seria um código como %f); por fim toda
# barra invertida dobra, porque o valor do arquivo passa antes pelo escape de texto comum.
argumento_exec() {
  printf '"%s"' "$(printf '%s' "$1" | sed -e 's/[\\"`$]/\\&/g' -e 's/%/%%/g' -e 's/\\/\\\\/g')"
}

# Um valor de texto comum do .desktop (a linha Path=): só a barra invertida ganha escape.
texto_desktop() {
  printf '%s' "$1" | sed -e 's/\\/\\\\/g'
}

icones="$dados/icons/hicolor/scalable/apps"
mkdir -p "$icones" "$dados/applications"
cp "$raiz/assets/rtc.svg" "$icones/rtc.svg"

# Os caminhos entram no modelo pelo awk, que copia o texto como está (o sed leria | & e \ como
# comandos). O atalho é escrito num arquivo temporário e só troca o antigo no fim, com mv: uma
# instalação que falha no meio não apaga o atalho que já funcionava.
atalho="$dados/applications/rtc.desktop"
temporario=""
trap 'rm -f "$temporario"' EXIT
# O dash não roda o trap de EXIT quando morre por sinal: sair pelo exit faz o trap rodar.
trap 'exit 1' HUP INT TERM
temporario=$(mktemp "$dados/applications/.rtc.XXXXXX")
arg_pasta=""
[ -z "$pasta" ] || arg_pasta=$(argumento_exec "$pasta")
if [ "$modo" = janela ]; then
  abrir="$(argumento_exec "$comando") --janela"
else
  abrir="gnome-terminal --class=rtc --maximize -- $(argumento_exec "$comando")"
fi
ARG_ABRIR=$abrir ARG_PASTA=$arg_pasta ARG_TRABALHO=$(texto_desktop "$trabalho") awk '
  function trocar(texto, marca, valor,   saida, i) {
    saida = ""
    while ((i = index(texto, marca)) > 0) {
      saida = saida substr(texto, 1, i - 1) valor
      texto = substr(texto, i + length(marca))
    }
    return saida texto
  }
  {
    linha = trocar($0, "@ABRIR@", ENVIRON["ARG_ABRIR"])
    linha = trocar(linha, "@TRABALHO@", ENVIRON["ARG_TRABALHO"])
    print trocar(linha, "@PASTA@", ENVIRON["ARG_PASTA"])
  }
' "$raiz/desktop/rtc.desktop" > "$temporario"
chmod 644 "$temporario"
mv -f "$temporario" "$atalho"

# Atualiza os caches, quando as ferramentas existem.
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t -f "$dados/icons/hicolor" 2>/dev/null || true
command -v update-desktop-database >/dev/null && update-desktop-database -q "$dados/applications" 2>/dev/null || true

echo "Atalho instalado: $atalho"
echo "Ícone instalado:  $icones/rtc.svg"
