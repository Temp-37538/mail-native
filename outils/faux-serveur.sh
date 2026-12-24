#!/usr/bin/env bash
# Remplit le faux serveur mail (GreenMail, déjà lancé) de dossiers et de mails
# inventés, pour essayer la fenêtre sans aucune vraie boîte.
# Usage : outils/faux-serveur.sh <dossier des programmes>
# L'adresse : moi@boite.example, la clé : cle.
set -euo pipefail

himalaya=$1/himalaya
travail=$(mktemp -d)
trap 'rm -rf "$travail"' EXIT
cd "$travail"
cat > serveur.toml <<'FIN'
[accounts.faux]
default = true
imap.server = "imap://127.0.0.1:3143"
imap.sasl.login.username = "moi@boite.example"
imap.sasl.login.password.raw = "cle"
smtp.server = "smtp://127.0.0.1:3025"
smtp.sasl.plain.username = "moi@boite.example"
smtp.sasl.plain.password.raw = "cle"
FIN

for dossier in Sent Archive Trash Spam; do
  "$himalaya" mailbox create "$dossier" -c serveur.toml > /dev/null
done

numero=0
mail() { # expéditeur, objet, minutes écoulées, type ; le corps par l'entrée standard
  numero=$((numero + 1))
  {
    printf 'From: %s\nTo: moi@boite.example\n' "$1"
    printf 'Subject: =?utf-8?B?%s?=\n' "$(printf %s "$2" | base64 -w0)"
    printf 'Date: %s\n' "$(LC_ALL=C date -R -d "-$3 minutes")"
    printf 'Message-ID: <faux-%s@boite.example>\nMIME-Version: 1.0\nContent-Type: %s\n\n' "$numero" "$4"
    cat
  } > mail.eml
  "$himalaya" message send mail.eml --no-save -c serveur.toml > /dev/null
}
texte='text/plain; charset=utf-8'
html='text/html; charset=utf-8'

mail 'Nora Petit <nora@voisins.example>' 'Clés du local' 4300 "$texte" <<'FIN'
Bonsoir,

J'ai laissé les clés du local chez le gardien. Tu peux passer les prendre avant 20 h.

Nora
FIN
mail 'Banque Oree <releves@oree.example>' 'Votre relevé de décembre est disponible' 1500 "$html" <<'FIN'
<html><head><style>p { color: #333 }</style></head><body><table><tr><td><h1>Votre relevé</h1></td></tr></table>
<p>Bonjour,</p><p>Votre relevé de compte du mois de <b>décembre</b> est disponible dans votre espace client.</p>
<p>Nous ne vous demanderons jamais votre code par mail.</p><p>Banque Orée</p></body></html>
FIN
mail 'Ecole Al-Bayane <cours@al-bayane.example>' "Cours d'arabe : leçon 4" 290 "$texte" <<'FIN'
As-salâmu ʿalaykum,

La leçon 4 porte sur la phrase nominale. À préparer pour la prochaine fois :

الكتابُ جديدٌ
البيتُ كبيرٌ

Le cours commence à 18 h 30.
FIN
mail 'Karim Belhadj <karim@amis.example>' 'Samedi matin ?' 95 "$texte" <<'FIN'
Salut,

Je passe dans ton coin samedi matin. On se retrouve vers 10 h ?

Karim
FIN
mail 'Lea Fontanel <lea@studio.example>' 'Plans du salon, version 3' 12 'multipart/mixed; boundary="coupe"' <<'FIN'
--coupe
Content-Type: text/plain; charset=utf-8

Bonjour,

Voici la troisième version des plans. J'ai tenu compte de tes remarques sur la fenêtre et la bibliothèque.

Dis-moi si on peut lancer le devis.

Léa
--coupe
Content-Type: application/pdf; name="plans-v3.pdf"
Content-Disposition: attachment; filename="plans-v3.pdf"
Content-Transfer-Encoding: base64

SW52ZW50w6k=
--coupe--
FIN
echo "$numero mails inventés"
