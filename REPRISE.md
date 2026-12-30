# Reprise du travail

État au 24 décembre 2026. À tenir à jour.

## Étape 1 : prouver la base

- Répétition sur un faux serveur mail (IMAP et SMTP) : réussie sous Linux, et avec les exe Windows sous Wine, coffre compris. Réussie aussi sur un vrai Windows, celui de GitHub Actions.
- Le workflow `Base` la refait sous Linux et Windows. Une étiquette `essai-*` publie en plus le dossier d'essai en préversion sur GitHub.
- Décidé par le propriétaire le 24 décembre : un seul exe, pas de zip. L'essai Gmail avec `essai.exe` est abandonné : Gmail et Outlook se connectent dans l'appli.
- Outlook se connecte par IMAP et SMTP : voir `crates/mail-app/README.md`.
- Gmail se connecte par IMAP et SMTP, avec un mot de passe d'application : Google bloque l'application de Pimalaya (24 décembre).
- La répétition ne couvre ni l'API de Gmail, ni la connexion Google : seule une vraie connexion dans l'appli les prouve.

- Essai réel réussi le 24 décembre, par internet, sur l'adresse AgentMail réservée à Claude (`essai imap`, depuis un vrai Windows) : synchro, lecture et recherche serveurs coupés, envoi mis en file, parti une seule fois et reçu. Le workflow le refait à chaque changement du code, avec le secret `AGENTMAIL_CLE`.
- AgentMail ne garde pas les brouillons par IMAP : ils n'y sont pas essayés. Il refuse aussi la recherche par date (`SENTSINCE`) : pas de `mail.filter.since` avec lui.
- AgentMail montre parfois un mail reçu avec des minutes de retard par IMAP (3 sur 10 après 30 s, le 24 décembre), alors qu'il est déjà arrivé : son propre compte de mails ne bouge pas et une réception neuve ne le voit pas non plus. Si `Boite` échoue sur « un mail n'arrive pas », lire les lignes « ici » et « réception neuve » : absent des deux, c'est AgentMail, pas l'appli.

## Plusieurs comptes

- L'appli en connecte plusieurs, avec une boîte commune et la barre de gauche de Spark. Essayé sur le faux Gmail et le faux Outlook ensemble, et en repartant d'un compte Outlook connecté avec la version d'avant : à confirmer par le propriétaire. Voir `crates/mail-app/README.md`.

## Dossiers de chaque adresse

- Dossiers Outlook et libellés Gmail, sous chaque adresse dans la barre de gauche. Essayé sur les faux Gmail et Outlook : à confirmer par le propriétaire sur ses vraies boîtes. Y ranger un mail reste à faire. Voir `crates/mail-app/README.md`.

## Mails mis en page et pièces jointes

- Affichés dans WebView2, verrouillés, images d'internet sur demande. Pièces jointes à voir, ouvrir et enregistrer. Sur fond sombre, avec un bouton pour revoir l'original. À confirmer par le propriétaire sur ses vrais mails. Voir `crates/mail-app/README.md`.

## Période des mails

- Un réglage remplace les 90 jours, jusqu'à « Toujours ». Essayé sur les faux Gmail et Outlook, et avec 50 000 mails sur dix ans : dix ans arrivent en 6 minutes environ et prennent 1 Go (mails légers, serveur sur la même machine), la liste et la lecture restent à 50 ms environ, 0,5 s au pire pendant une réception. Réduire ne supprime rien sur le serveur (vérifié dans le journal des faux serveurs). À confirmer par le propriétaire sur ses vraies boîtes, surtout la durée. Voir `crates/mail-app/README.md`.

## Agents IA

- `Mail.exe agents` (commandes et skill, ou MCP) donne les mails de tous les comptes à un agent, fenêtre ouverte ou fermée. Essayé sur les faux Gmail et Outlook. Voir `crates/mail-app/README.md`.
- L'agent lit seulement, sauf ce que le propriétaire permet, adresse par adresse. Un envoi peut attendre sa validation dans la fenêtre : c'est un choix, pas imposé. L'écran est dans les réglages, « IA ».
- Essayé par le propriétaire avec Claude Code (25/12/2026). Corrigé ensuite : jusqu'à 25 s d'attente pendant une synchro, l'ancien dossier montré après un rangement, pas de commande pour supprimer un brouillon d'agent.
- Son inspection du 25/12/2026 : les réponses donnent l'heure de la dernière relève au lieu de « up to date », disent quand la recherche est incomplète, et `relever` va chercher les nouveaux mails. Depuis le 26 décembre, le serveur prévient l'appli (IDLE, par Carillon).
- Un envoi mis en file par un autre programme que la fenêtre devient un brouillon.

## Écrire et répondre

- 27 décembre 2026 : fermer juste après « Envoyer » ne retarde plus le mail, répondre à son propre envoi s'adresse aux bonnes personnes, une réponse reprise des brouillons reste dans sa conversation, un fichier de brouillons abîmé ne bloque plus le compte. Essayé et validé par le propriétaire (exe 0.1.184). Voir `crates/mail-app/README.md`, « Les réglages ».
- 27 décembre 2026 : joindre des fichiers à un mail, et garder ceux d'un mail transféré. Essayé et validé par le propriétaire (exe 0.1.184).
- 27 décembre 2026 : « Répondre à tous », bouton et touche A. Essayé et validé par le propriétaire (exe 0.1.184).
- 27 décembre 2026 : gras, listes et une signature par adresse. Essayé sur le faux Gmail et dans la fenêtre sous Linux. Essayé et validé par le propriétaire (exe 0.1.184). L'italique n'a pas été demandé.
- 28 décembre 2026 : un mail venu d'une autre de ses adresses était pris pour un mail envoyé : « Répondre » s'adressait à tous ses destinataires, soi compris, et « Répondre à tous » manquait. Corrigé. Essayé et validé par le propriétaire (exe 0.1.184).
- 28 décembre 2026 : une signature réglée pendant l'écriture d'un mail n'y était pas ajoutée. Corrigé. Essayé et validé par le propriétaire (exe 0.1.184).

## Conversations

- 27 décembre 2026 : les mails d'un même échange tiennent sur une ligne et se lisent à la suite. Essayé sous Linux sur un faux Gmail. Essayé et validé par le propriétaire (exe 0.1.184). Voir `crates/mail-app/README.md`, « Les conversations ».
- 28 décembre 2026 : après son essai, « Répondre » en bouton blanc au bas d'une conversation et d'un mail, et la même police dans tous les mails : une conversation avec un mail mis en page passait en Segoe UI et en Arial. Essayé et validé par le propriétaire (exe 0.1.184).
- 29 décembre 2026 : le texte reste désagréable à lire pour le propriétaire, même en zoomant. Inter sur gris très foncé (24) remplace Geist sur noir, choisi par lui parmi quatre images dessinées sous Windows : lettres moins serrées, contraste moins fort. Fusionné par le propriétaire le 30 décembre (exe 0.1.188).

## Sécurité

- 25 décembre 2026 : destinataires, mails démesurés et téléchargements des agents revus, puis liens, brouillons, envoi, pièces jointes et retrait d'un compte. À essayer par le propriétaire. Voir `crates/mail-app/README.md`.

## Notifications

- 27 décembre 2026 : Windows annonce les nouveaux mails quand la fenêtre n'est pas devant. Essayé et validé par le propriétaire (exe 0.1.151, puis l'adresse qui reçoit retirée à sa demande). Voir `crates/mail-app/README.md`, « Les réglages ».
- 27 décembre 2026 : un bouton de la notification copie le code de connexion reçu par mail. Essayé et validé par le propriétaire (exe 0.1.184).
- 28 décembre 2026 : la notification montre autant de texte que celle de Spark (tout le début gardé du mail, Windows coupe). Essayé et validé par le propriétaire (exe 0.1.184).

## Icône près de l'horloge

- 30 décembre 2026 : une enveloppe dans la zone de notification tant que l'appli tourne. À confirmer par le propriétaire dans l'exe d'essai. Voir `crates/mail-app/README.md`, « Les réglages ».

## Ouverture

- 28 décembre 2026 : fermée agrandie, la fenêtre ne semble plus s'écraser au lancement, comme dans `iptv-native`. Essayé et validé par le propriétaire (exe 0.1.184). Voir `crates/mail-app/README.md`, « À savoir ».

## Vitesse

- 26 décembre 2026 : mesuré avec 50 000 mails sur un faux Gmail. Ce qui coûtait : toute la boîte relue après chaque réception (0,9 s, contre 4 ms), Neverest qui recharge toute la boîte chaque minute (12 s), un vieux mail marqué « lu » ou « suivi » qui n'arrive dans Gmail qu'après 15 s, et la mémoire. Une PR par sujet, « 10WH (10x Win Hunt) ». Essayé et validé par le propriétaire (exe 0.1.131).
- 26 décembre 2026 : un mail arrive dès que le serveur le reçoit, au lieu d'attendre la minute. Essayé et validé par le propriétaire (exe 0.1.131). Voir `crates/mail-app/README.md`, « À savoir ».
- 27 décembre 2026 : recherche dix fois plus rapide (20 000 mails : 19 ms par lettre au lieu de 190, sous Linux), et plus aucun mail oublié au-delà de 2 000 résultats. Essayé et validé par le propriétaire (exe 0.1.144).
- 27 décembre 2026 : à l'ouverture, la liste des mails vient d'un fichier de la dernière fois et seul ce qui a changé est relu (`mail-store/src/kept.rs`). 40 000 mails en réception, sous Linux : 0,09 s au lieu de 0,78, et 0,17 au lieu de 1,57 quand rien n'est en mémoire. Sous Windows, 18 000 mails, faux Gmail : liste affichée à 0,35 s au lieu de 0,75. Essayé et validé par le propriétaire (exe 0.1.151).
- Déjà rapide, à ne pas reprendre : dessin de la fenêtre, passage d'un mail à l'autre, ouverture, démarrage d'une petite boîte.
- Lire la boîte à part, sans la bloquer, a été essayé et écarté : la base répond parfois par une erreur.

## Le code

- `crates/coffre` : lit et enregistre les jetons dans le coffre de Windows. Ortie l'appelle (`coffre lire <nom>`, `coffre ecrire <nom>`). Une entrée du coffre est limitée à 2560 octets : les secrets y sont découpés.
- `crates/essai` : le parcours de l'étape 1, le même en répétition et sur Gmail. À retirer quand la base sera acquise.
- `outils/telecharger.sh` : les programmes de Pimalaya, versions et empreintes figées. Neverest 1.0.0 et Himalaya 3.0.0 partagent `io-pimdir` 1.0.0 : les changer ensemble. Carillon 1.0.0 ne lit pas le stockage.

Répéter sous Linux : `outils/telecharger.sh linux paquet`, `cargo build -p essai`, copier `target/debug/essai` dans `paquet/`, puis `paquet/essai repetition paquet/greenmail.jar` (il faut Java).

Construire les exe Windows sous Linux : `gcc-mingw-w64-x86-64`, puis `CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc cargo build --release --locked --target x86_64-pc-windows-gnu`.

La CI : un travail compile, les essais prennent son résultat et tournent ensemble, chacun sur son ordinateur avec ses faux serveurs (`interface.yml`). Un nouvel essai lent va dans son propre travail. Chaque workflow a son nom de cache : sans cela, le plus court efface celui des autres.

L'exe du propriétaire, `Mail.exe`, sort de `main`. Un exe d'essai porte sa version (`Mail-essai-0.1.140.exe`) et ne remplace pas les précédents ; la branche qui le publie est dans le travail `publier` de `interface.yml`.

## Appris

- Himalaya, sur le stockage local, n'ouvre aucun réseau et n'a besoin d'aucun secret. Son serveur MCP est en lecture seule sans `--allow-write` ni `--allow-send`.
- Un brouillon mis en file n'est listé qu'après `neverest sync --queue-only`, qui marche sans réseau. Un envoi attend un vrai `neverest sync`, ou `--intents-only`.
- Une synchro sans réseau sort avec le code 4 et garde la file intacte.
- `himalaya message compose --save` marque le brouillon comme lu, sans le drapeau `\Draft` d'IMAP. À poser soi-même depuis l'appli, sauf sur Gmail où le libellé suffit.
- Pour qu'un essai ne supprime rien sur le serveur : `item.delete = false`. `item.create` doit alors être écrit aussi, sinon Neverest refuse la configuration.
