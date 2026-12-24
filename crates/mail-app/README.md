# La fenêtre

Au 24 décembre 2026 : un seul exe, connecté à Gmail ou à Outlook. Rien n'a encore été essayé avec un vrai compte Gmail ou Outlook : seulement avec les faux Gmail et Microsoft de `outils`. Lire, chercher, écrire, répondre, envoyer, suivre, archiver, mettre à la corbeille, annuler.

## Le code

- `crates/mail-data` : ce que la fenêtre demande à une boîte mail (`Mailbox`), et une boîte fictive (`demo`, avec la variable `MAIL_DEMO`). Aucune dépendance.
- `crates/mail-store` : la vraie réponse à `Mailbox`. Elle lit le stockage local de Neverest, y met les actions en attente et lance Neverest, seul à parler au serveur. L'accès va dans le coffre de Windows. `google.rs` et `microsoft.rs` ont ce qui est propre à chacun, `ortie.rs` la connexion par le navigateur, pour Microsoft, et `moves.rs` les déplacements de Gmail. Les boîtes à mot de passe (AgentMail) ne servent qu'aux essais : aucun écran n'en demande.
- `crates/mail-app` : l'interface zgx. `session.rs` passe de l'écran de connexion aux mails, `carried.rs` déballe Neverest, Himalaya et Ortie, emportés dans l'exe.

Pour Gmail, Neverest et Himalaya lisent le mot de passe dans le coffre. Pour Outlook, Neverest demande un jeton à Ortie, qui lit et écrit le coffre en appelant l'exe lui-même : `Mail.exe coffre lire <nom>` et `ecrire <nom>`.

Tout est dans `%LOCALAPPDATA%\mail-native` : `outils`, le stockage, `brouillons.json`, `deplacements.json`, `compte.json` (l'adresse, jamais l'accès) et `journal-*.txt`, la dernière erreur de chaque sorte.

## Gmail

- Par IMAP et SMTP, avec un mot de passe d'application : 16 lettres que la personne crée dans son compte Google, une fois la validation en deux étapes activée. L'appli refuse tout ce qui n'a pas cette forme, d'abord le mot de passe du compte.
- Pas par l'application que Pimalaya a déclarée chez Google : elle n'est pas validée, et Google affiche « Cette appli est bloquée » (constaté le 24 décembre 2026). C'est ce qu'il montre quand une application non validée a atteint ses 100 personnes, limite qui ne se remet pas à zéro (<https://support.google.com/cloud/answer/7454865>). La remettre seulement si Google valide Pimalaya : le code est dans l'historique (`2c7492b`).
- Google supprime les mots de passe d'application quand celui du compte change : il faut alors en créer un autre. Il n'en propose pas aux comptes en Protection Avancée, ni à ceux dont la validation en deux étapes n'a que des clés de sécurité (<https://support.google.com/accounts/answer/185833>).
- Neverest n'a le droit ni d'ajouter ni de supprimer (`item.create` et `item.delete` à `false`). Un déplacement attend dans `deplacements.json`, puis Himalaya le demande à Gmail en une seule commande (`UID MOVE`) avant chaque réception : le mail reste le même. Ne pas revenir à la file de Neverest pour Gmail.
- Les dossiers reçus sont choisis à la connexion d'après leur rôle, car leurs noms suivent la langue du compte. Si elle change, il faut se reconnecter. « Tous les messages » n'est pas reçu : il répète les autres.
- Les mails des 90 derniers jours sont reçus (`SINCE`). Gmail n'a pas d'archives : l'appli crée un libellé « Archive » et y range.
- Un mail envoyé ne quitte « Envoyés » que pour la corbeille.

## Outlook

- Par IMAP et SMTP, avec l'application déclarée chez Microsoft par Pimalaya. Pas par Graph : depuis novembre 2026, il répond « accepté » à des envois de comptes personnels qui n'arrivent jamais (`550 5.7.501 AS(130)`, <https://learn.microsoft.com/answers/c/2913248>). À revoir si Microsoft corrige.
- Microsoft interdit l'envoi SMTP à beaucoup de comptes récents (`535 5.7.139`), sans réglage connu pour l'ouvrir. L'appli l'essaie à la connexion, le dit, et un mail qui ne part pas redevient un brouillon.
- IMAP peut être coupé dans les réglages d'outlook.com : le message d'erreur dit où l'activer.
- L'adresse est demandée avant : Microsoft ne la donne pas avec cet accès.
- Microsoft range lui-même une copie des envois (`files_sent`). Il n'a pas d'adresse pour rendre l'accès : se déconnecter efface le jeton du PC, et l'autorisation se retire dans le compte Microsoft.
- Les mails des 90 derniers jours sont reçus, de tous les dossiers.

## Reste à faire

- plusieurs comptes ;
- les mails HTML (WebView2, JavaScript coupé, images distantes bloquées) : leur texte seul s'affiche ;
- les pièces jointes : elles s'affichent, mais ne s'ouvrent pas et ne s'ajoutent pas ;
- les dossiers propres au compte : `Role` n'a que les six habituels ;
- les brouillons restent sur le PC ;
- les notifications.

## À savoir

- `App::ask` fait le travail de la boîte sur un autre fil, dans l'ordre demandé. `App::exchange` attend le serveur sur un deuxième : chaque minute, après un changement, après un envoi et sur F5.
- Un mail compte comme lu après 0,6 s : ceux que les flèches traversent restent non lus.
- Les raccourcis sont dans `screens/shell.rs`, et leur liste affichée dans `screens/help.rs` : changer les deux ensemble.
- Le style : police Geist, fond noir, trois gris de bordure choisis dans `ui.rs` (`LINE` entre les lignes, `BORDER` entre les parties, `EDGE` autour des boutons, des champs et des dialogues). Le blanc est réservé au texte, au mail ouvert, aux non lus et au bouton principal. Des bordures blanches ont été essayées et jugées trop fortes. Sous Windows 11, `native.rs` donne la même couleur au bord de la fenêtre.
- Les pièges de zgx sont dans `REPRISE.md` d'`iptv-native`.
- Dans zgx, `.tooltip` se met en dernier : un clic ajouté après va à l'info-bulle, et le bouton ne fait rien à la souris. `icon_button` prend donc son clic en paramètre. Essayer aussi à la souris, pas seulement au clavier.

## Vérifier son travail

- `cargo test -p mail-app -p mail-data -p mail-store`, `cargo clippy -p mail-app -p mail-data -p mail-store --all-targets -- -D warnings`, `cargo fmt`.
- Sous Linux sans écran : `libdbus-1-dev`, `xvfb`, `openbox`, `xdotool`, `libxkbcommon-x11-0`. Lancer dans `dbus-run-session` avec `ZGX_RENDERER=gpu`.
- Sans vrai compte : `node outils/faux-google/serveur.mjs <dossier>` (adresse et mot de passe en tête du fichier), et ouvrir l'appli avec `MAIL_GOOGLE=<dossier>`, `MAIL_OUTILS` (le dossier des programmes) et `MAIL_DOSSIER` (où ranger).
- Pour Outlook : `node outils/faux-microsoft/serveur.mjs <dossier> <greenmail.jar>`, puis `MAIL_MICROSOFT=<dossier>`. `moi@boite.example` marche, `neuf@` ne peut pas envoyer, `ferme@` a IMAP coupé.
- Workflow **Boite** : `mail-store` sous Windows, sur un faux serveur, sur les faux Gmail et Microsoft, puis sur l'adresse AgentMail d'essai.
- Workflow **Interface** : construit l'exe, l'ouvre sous Windows sur le faux Gmail, se connecte, répond, archive à la souris, photographie, puis remplace les fichiers de la préversion `maquette` (`Mail.exe` et les captures).
- L'exe sans GitHub, depuis Linux : `mingw-w64`, `rustup target add x86_64-pc-windows-gnu`, puis `MAIL_OUTILS_GZ=<dossier des .gz> cargo build --release --locked -p mail-app --target x86_64-pc-windows-gnu`.
