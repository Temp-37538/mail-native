#!/usr/bin/env bash
# Télécharge les programmes de Pimalaya, aux versions figées, dans un dossier.
# Usage : outils/telecharger.sh linux|windows <dossier>
# Pour changer de version : modifier la version et ses empreintes ensemble.
set -euo pipefail

systeme=$1
dossier=$2
mkdir -p "$dossier"
travail=$(mktemp -d)
trap 'rm -rf "$travail"' EXIT

prendre() { # adresse, empreinte, fichier
  curl -fsSL --retry 5 --retry-all-errors -o "$3" "$1"
  echo "$2  $3" | sha256sum -c - > /dev/null
}

programme() { # nom, version, empreinte linux, empreinte windows, empreinte de la licence
  local binaire=$1 empreinte=$3
  if [ "$systeme" = windows ]; then
    binaire=$1.exe
    empreinte=$4
  fi
  prendre "https://github.com/pimalaya/$1/releases/download/$2/$1.x86_64-$systeme.tgz" "$empreinte" "$travail/$1.tgz"
  tar -xzf "$travail/$1.tgz" -C "$dossier" "$binaire"
  # Sa licence doit accompagner le programme.
  prendre "https://raw.githubusercontent.com/pimalaya/$1/$2/LICENSE-MIT" "$5" "$dossier/LICENCE-$1.txt"
  echo "$1 $2"
}

# Neverest 1.0.0 et Himalaya 3.0.0 partagent io-pimdir 1.0.0 : les changer ensemble.
programme neverest v1.0.0 \
  4b0d4e9b9ddbcd57ede8482f94f4bba8d0c117459363a9c0e831fe8599440163 \
  9d5cbbd352c0219a4c550fd9acf93d087e836f8add6cbb5e078aedaff1290ffe \
  7de53e8a5165ccbacea541484cc25b7de493914a09333c295e690f242249f285
programme himalaya v3.0.0 \
  508514408465f03578b36d2c57e7ad5bbcfd023193931d7524a3a36664a2128b \
  07c8dcd7d5b01788661d3a2cb23aa4d683b14ff737370dad230df1a98480c103 \
  94bc721fc860b328c7e46cd6fbd8abe272de507af391c40ce51e68ddb0fd098e
programme ortie v3.1.0 \
  2ea194ef3d83b992bca31171c1b7700c36dbaec90e9a9bd8c2cb84f3c8b83c60 \
  38ad31f1a349413669d25419d55f5ff2a78a180471be090d2e2b10846cc9b65d \
  19a9986beb0800ddd72034fcef1601ee02440203aca4fb444f3eecd04e23ce30
programme carillon v1.0.0 \
  9878f4f58f0f1a300a9eb2845bc8d4e85e5bb4b1f0abc842ca7083165de0d59f \
  ce55a7c4b74e52b4ebdc71f8c99d8bd84a9e3931d5524cae3e1cc259dc52e06b \
  7de53e8a5165ccbacea541484cc25b7de493914a09333c295e690f242249f285

# Les applications de Pimalaya chez Google et Microsoft, publiées dans la
# documentation d'Ortie.
prendre https://raw.githubusercontent.com/pimalaya/ortie/v3.1.0/README.md \
  f35c2dde7294d6f8480043bdfa1f2200f434061c3265edc8a8c1bde4a427ec0f "$travail/ortie.md"
application() { # nom dans la documentation, fichier
  sed -n "/^\[accounts\.$1\]/,/^\`\`\`/p" "$travail/ortie.md" \
    | grep -E '^(\[accounts|client-|extras\.|endpoints\.)' \
    | sed "s/^\[accounts\.$1\]/[accounts.essai]\ndefault = true/" > "$dossier/$2"
  grep -q '^client-id' "$dossier/$2"
}
application google google.toml
application microsoft-imap-smtp microsoft.toml

# Le faux serveur mail de la répétition.
prendre https://repo1.maven.org/maven2/com/icegreen/greenmail-standalone/2.1.18/greenmail-standalone-2.1.18.jar \
  8f019f365616fd530a0ca68460a29bd65df646301f89ac4b762981813f0d1387 "$dossier/greenmail.jar"
