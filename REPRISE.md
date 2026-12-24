# Reprise du travail

État au 24 décembre 2026. À tenir à jour.

## Étape 1 : prouver la base

- Répétition sur un faux serveur mail (IMAP et SMTP) : réussie sous Linux ; le workflow `Base` la refait sous Linux et Windows à chaque changement.
- Reste à faire par le propriétaire : l'essai sur une boîte Gmail d'essai, avec `essai.exe`. Puis le même avec Outlook.
- La répétition ne couvre ni l'API de Gmail, ni la connexion Google : seul l'essai réel les prouve.

## Le code

- `crates/coffre` : lit et enregistre les jetons dans le coffre de Windows. Ortie l'appelle (`coffre lire <nom>`, `coffre ecrire <nom>`). Une entrée du coffre est limitée à 2560 octets : les secrets y sont découpés.
- `crates/essai` : le parcours de l'étape 1, le même en répétition et sur Gmail. À retirer quand la base sera acquise.
- `outils/telecharger.sh` : les programmes de Pimalaya, versions et empreintes figées. Neverest 1.0.0 et Himalaya 3.0.0 partagent `io-pimdir` 1.0.0 : les changer ensemble.

Répéter sous Linux : `outils/telecharger.sh linux paquet`, `cargo build -p essai`, copier `target/debug/essai` dans `paquet/`, puis `paquet/essai repetition paquet/greenmail.jar` (il faut Java).

## Appris

- Himalaya, sur le stockage local, n'ouvre aucun réseau et n'a besoin d'aucun secret. Son serveur MCP est en lecture seule sans `--allow-write` ni `--allow-send`.
- Un brouillon mis en file n'est listé qu'après `neverest sync --queue-only`, qui marche sans réseau. Un envoi attend un vrai `neverest sync`, ou `--intents-only`.
- Une synchro sans réseau sort avec le code 4 et garde la file intacte.
- `himalaya message compose --save` marque le brouillon comme lu, sans le drapeau `\Draft` d'IMAP. À poser soi-même depuis l'appli, sauf sur Gmail où le libellé suffit.
- Neverest supprime sur le serveur par défaut : `item.delete = false` pour les essais. `item.create` doit alors être écrit aussi.
