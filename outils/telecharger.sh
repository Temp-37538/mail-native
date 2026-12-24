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
  curl -fsSL --retry 3 -o "$3" "$1"
  echo "$2  $3" | sha256sum -c - > /dev/null
}

programme() { # nom, version, empreinte linux, empreinte windows
  local base="https://github.com/pimalaya/$1/releases/download/$2/$1.x86_64-$systeme"
  if [ "$systeme" = windows ]; then
    prendre "$base.zip" "$4" "$travail/$1.zip"
    unzip -qo "$travail/$1.zip" "$1.exe" -d "$dossier"
  else
    prendre "$base.tgz" "$3" "$travail/$1.tgz"
    tar -xzf "$travail/$1.tgz" -C "$dossier" "$1"
  fi
  echo "$1 $2"
}

# Neverest 1.0.0 et Himalaya 3.0.0 partagent io-pimdir 1.0.0 : les changer ensemble.
programme neverest v1.0.0 \
  4b0d4e9b9ddbcd57ede8482f94f4bba8d0c117459363a9c0e831fe8599440163 \
  f99ff1a6a35892b4b5f1f0ccb36433ad9ad956d12ca7ff1615203b93dd767781
programme himalaya v3.0.0 \
  508514408465f03578b36d2c57e7ad5bbcfd023193931d7524a3a36664a2128b \
  c4db8f443a583c04bca2c9eb03f4635a45e42c66bd34543c6f4cbae6e545f2b3
programme ortie v3.1.0 \
  2ea194ef3d83b992bca31171c1b7700c36dbaec90e9a9bd8c2cb84f3c8b83c60 \
  3ca114d7f62ee3c00e0b49f3e8b0d10a41349e3ba77e7c3ab7ef079dda4cfb52

# L'application Google de Pimalaya, publiée dans la documentation d'Ortie.
prendre https://raw.githubusercontent.com/pimalaya/ortie/v3.1.0/README.md \
  f35c2dde7294d6f8480043bdfa1f2200f434061c3265edc8a8c1bde4a427ec0f "$travail/ortie.md"
sed -n '/^\[accounts\.google\]/,/^```/p' "$travail/ortie.md" \
  | grep -E '^(\[accounts|client-|extras\.|endpoints\.)' \
  | sed 's/^\[accounts\.google\]/[accounts.essai]\ndefault = true/' > "$dossier/google.toml"
grep -q '^client-id' "$dossier/google.toml"

# Le faux serveur mail de la répétition.
prendre https://repo1.maven.org/maven2/com/icegreen/greenmail-standalone/2.1.18/greenmail-standalone-2.1.18.jar \
  8f019f365616fd530a0ca68460a29bd65df646301f89ac4b762981813f0d1387 "$dossier/greenmail.jar"
