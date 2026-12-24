# La fenêtre

Maquette au 24 décembre 2026 : la fenêtre complète, sur une boîte fictive. Aucun compte, aucun réseau, aucun envoi. Rien n'est gardé à la fermeture, sauf la place de la fenêtre.

## Le code

- `crates/mail-data` : ce que la fenêtre demande à une boîte mail (`Mailbox`), et la boîte fictive (`demo`). Aucune dépendance.
- `crates/mail-app` : l'interface zgx. Elle ne connaît que `Mailbox`.

## Brancher les vrais mails

Écrire une deuxième réponse à `Mailbox`, sur le stockage local que lit Himalaya, et la donner dans `run()` de `main.rs` à la place de `Demo`. Restent alors à adapter :

- les mails HTML (WebView2, JavaScript coupé, images distantes bloquées) : la maquette n'affiche que du texte ;
- l'envoi : « Envoyer » range le mail dans les brouillons, et le dit ;
- les pièces jointes : elles s'affichent, mais ne s'ouvrent pas et ne s'ajoutent pas ;
- l'arrivée de nouveaux mails : appeler `App::refresh` ;
- les dossiers propres au compte : `Role` n'a que les cinq habituels.

## À savoir

- `App::ask` fait tout le travail de la boîte sur un seul autre fil, dans l'ordre demandé.
- Un mail compte comme lu après 0,6 s : ceux que les flèches traversent restent non lus.
- Les raccourcis sont dans `screens/shell.rs`, et leur liste affichée dans `screens/help.rs` : changer les deux ensemble.
- Le style : police Geist, fond noir, trois gris de bordure choisis dans `ui.rs` (`LINE` entre les lignes, `BORDER` entre les parties, `EDGE` autour des boutons, des champs et des dialogues). Le blanc est réservé au texte, au mail ouvert, aux non lus et au bouton principal. Des bordures blanches ont été essayées et jugées trop fortes. Sous Windows 11, `native.rs` donne la même couleur au bord de la fenêtre.
- Les pièges de zgx sont dans `REPRISE.md` d'`iptv-native`.

## Vérifier son travail

- `cargo test -p mail-app -p mail-data`, `cargo clippy -p mail-app -p mail-data --all-targets -- -D warnings`, `cargo fmt`.
- Sous Linux sans écran : `libdbus-1-dev`, `xvfb`, `openbox`, `xdotool`, `libxkbcommon-x11-0`. Lancer dans `dbus-run-session` avec `ZGX_RENDERER=gpu`.
- GitHub Actions, workflow **Interface** : construit l'exe, l'ouvre et le photographie sous Windows, puis remplace les fichiers de la préversion `maquette` (`Mail.exe` et les captures).
- L'exe sans GitHub, depuis Linux : `mingw-w64`, `rustup target add x86_64-pc-windows-gnu`, puis `cargo build --release --locked -p mail-app --target x86_64-pc-windows-gnu`.
