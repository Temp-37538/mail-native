# mail-native

Appli mail native en Rust pour Windows, qui remplace Spark. Tout est local : pas de serveur à nous.

## Base

Pimalaya (github.com/pimalaya), versions figées. Ne réécrire ni IMAP, ni SMTP, ni la synchro.

- Neverest : synchronise les comptes dans un stockage local pimdir.
- `io-pimdir` : la fenêtre lit ce stockage et y met ses actions en attente.
- Himalaya, non modifié : CLI et MCP des agents, sur le même stockage, fenêtre fermée.
- Ortie : OAuth. Carillon : arrivée des nouveaux mails.

## Interface

- zgx, à la même révision que `Temp-37538/iptv-native`, qui sert de modèle (fenêtre, thème, exe unique, GitHub Actions) et ne se modifie pas.
- Sombre, épurée, très rapide, dans l'esprit de Zeron.
- Mails HTML dans WebView2 : JavaScript coupé, images distantes bloquées par défaut.

## Règles

- Mots de passe et jetons dans le coffre de Windows uniquement, jamais dans le dépôt, les journaux ou les captures.
- Agents en lecture seule par défaut. Aucun envoi sans validation du propriétaire.
- Aucun essai destructeur sur une vraie boîte mail.
- Une branche et une PR par travail. Rien n'est fusionné sans l'accord du propriétaire.
- Réponses courtes, en français. À une simple question, répondre sans lancer d'action.
- Les essais sous Windows sont faits par le propriétaire.

## Étapes

1. Prouver la base, sans interface : synchro d'une boîte d'essai, lecture et recherche hors ligne avec Himalaya, brouillon et envoi par la file d'attente. Si ça bloque, le dire et proposer une autre base.
2. Ajout d'un compte, dossiers, liste, lecture.
3. Écrire, répondre, transférer, pièces jointes, brouillons.
4. Recherche, conversations, archiver, supprimer, annuler, raccourcis, notifications.
5. Plusieurs comptes et boîte unifiée.

Plus tard : envoi différé, rappels.

L'avancement et les décisions sont dans `REPRISE.md`, à tenir à jour.
