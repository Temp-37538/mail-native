# La fenêtre

Au 24 décembre 2026 : un seul exe, connecté à plusieurs boîtes Gmail et Outlook à la fois. Rien n'a encore été essayé avec un vrai compte Gmail ou Outlook : seulement avec les faux Gmail et Microsoft de `outils`. Lire, chercher, écrire, répondre, envoyer, suivre, archiver, mettre à la corbeille, annuler.

## Le code

- `crates/mail-data` : ce que la fenêtre demande à une boîte mail (`Mailbox`), plusieurs comptes vus ensemble (`Accounts`), et trois boîtes fictives (`demo`, avec la variable `MAIL_DEMO`). Aucune dépendance.
- `crates/mail-store` : la vraie réponse à `Mailbox`. Elle lit le stockage local de Neverest, y met les actions en attente et lance Neverest, seul à parler au serveur. Un dossier se lit par pages, chacune réduite aussitôt à ce que la liste montre : ce que le stockage en dit prend bien plus de mémoire. L'accès va dans le coffre de Windows. `google.rs` et `microsoft.rs` ont ce qui est propre à chacun, `ortie.rs` la connexion par le navigateur, pour Microsoft, et `moves.rs` les déplacements de Gmail. Les boîtes à mot de passe (AgentMail) ne servent qu'aux essais : aucun écran n'en demande.
- `crates/mail-app` : l'interface zgx. `session.rs` passe de l'écran de connexion aux mails, `carried.rs` déballe Neverest, Himalaya, Ortie et Carillon, emportés dans l'exe.

Pour Gmail, Neverest et Himalaya lisent le mot de passe dans le coffre. Pour Outlook, Neverest demande un jeton à Ortie, qui lit et écrit le coffre en appelant l'exe lui-même : `Mail.exe coffre lire <nom>` et `ecrire <nom>`.

Tout est dans `%LOCALAPPDATA%\mail-native` : `outils`, le stockage, `brouillons.json`, `deplacements.json`, `compte.json` (l'adresse, jamais l'accès) et `journal-*.txt`, la dernière erreur de chaque sorte.

## Plusieurs comptes

- Le premier compte reste dans `%LOCALAPPDATA%\mail-native`, où il était quand il n'y en avait qu'un. Les suivants ont chacun leur dossier, `comptes\2`, `comptes\3`…, avec leurs configurations, leur stockage, leurs brouillons et leur entrée du coffre (`compte-2`…). `mail_store::Homes` les trouve.
- Rien n'est partagé entre comptes : une panne, un verrou ou un mot de passe refusé ne concerne que le sien. Chacun a son propre fil d'échange (`app::Line`). Redonner un accès (`Store::renew`) garde l'ancien si le nouveau est refusé.
- Un mail est désigné par `MailId` : le numéro du compte et son id dans ce compte.
- Une réponse part toujours de l'adresse qui a le mail. Un nouveau mail, un transfert ou un brouillon peut changer d'adresse.
- Agents : `himalaya-comptes.toml` donne tous les comptes, chacun sous son adresse (`-a adresse`). `himalaya.toml` ne donne que le premier.

## Les agents IA

Un agent qui a un terminal, comme Claude Code, utilise les commandes de `Mail.exe` : `Mail.exe agents chercher "lampe"`, et `Mail.exe agents` pour les voir toutes. Un skill les lui apprend. `commands::install_skill` l'écrit dans `~/.claude/skills/mail-native`, `remove_skill` l'enlève, et la fenêtre le met à jour à son ouverture s'il est là.

Pour les programmes sans terminal, les mêmes outils par MCP : `Mail.exe agents mcp`.

Exemple de demande : « Cherche dans mes mails quand arrive ma lampe. »

- Le code est dans `mail-store/src/agents.rs`, et `commands.rs` pour les commandes, qui passent par les mêmes contrôles. Himalaya répond (`himalaya mcp`, lancé pour une seule question) ; l'appli ajoute tous les comptes à la fois et la recherche dans tous les dossiers (`mail_search`, sur `himalaya pimdir search`).
- Les droits sont dans `droits-agents.json` (`mail-store/src/rights.rs`), adresse par adresse : lire, pièces jointes, brouillons, ranger, envoyer. Les deux premiers sont permis au départ, les autres non. Écrit dès la première lecture, relu à chaque demande ; un fichier abîmé interdit tout.
- Les changements passent par `mail-store/src/asks.rs`. Un seul programme à la fois a les brouillons et les déplacements d'une boîte : celui qui a le verrou (`fenetre.verrou`). Fenêtre ouverte, l'agent dépose sa demande dans `demandes` et la fenêtre la fait ; fermée, il la fait lui-même et l'envoie au serveur, sans attendre de réception pour « lu » et « suivi » de Gmail. Les droits sont vérifiés des deux côtés, au moment de faire.
- « Envoyer » a trois choix par adresse (`Sending`) : Bloqué, Avec ma validation, Direct. Avec validation, le mail attend dans `envois-agents.json` (`mail-store/src/requests.rs`), hors des brouillons et de la file. Une ligne au-dessus de la liste le dit, « Relire » l'ouvre (`screens/request.rs`) : rien ne s'ouvre tout seul, pour ne pas valider par un clic déjà parti. Ce qui part est ce que la fenêtre a montré, même si le fichier change. Aucune commande ne valide ; `envois` (`send_list`) dit seulement ce que chaque mail est devenu.
- Himalaya est toujours lancé sans `--allow-write` ni `--allow-send`.
- `telecharger` met toujours les pièces jointes dans Téléchargements, répertoire « Mail » : ni l'agent ni un mail n'en choisissent un autre. Windows apprend qu'elles viennent d'internet (`mail-store/src/mark.rs`).
- Un mail envoyé en « Direct » qui n'est pas encore parti redevient un brouillon si le propriétaire retire ce choix. Répondre à un mail demande aussi le droit de lire.
- Limite : sous la même session Windows, un agent qui a un terminal peut modifier `droits-agents.json`, lire les mails avec Himalaya, ou lire le coffre et se connecter au serveur sans l'appli. Aucun fichier ni mot de passe local n'y change rien. Le programme de l'agent (Claude Code demande l'accord avant une commande) est la barrière pour ça.
- Aucune lecture n'attend une réception. Fenêtre fermée et dernière réception vieille de plus de 3 minutes, la question suivante en lance une (Neverest) et répond avec ce qui est là. Pas s'il reste des actions en attente : Neverest les ferait partir, et c'est à la fenêtre de le faire.
- Chaque réponse finit par l'heure de la dernière relève : celle où le serveur a été interrogé, donc un mail arrivé après n'y est pas. Elle vient de `recu.txt` ou du stockage, la plus récente des deux. `relever` (`mail_receive`) relève tout de suite : la fenêtre ouverte le fait elle-même (`Mailbox::is_wanted`, regardé chaque seconde), et l'agent attend son résultat 90 s au plus.
- L'index de recherche ne suit qu'à la fin d'une réception. D'ici là, `notSearched` compte les mails déjà là qu'il ne connaît pas (`unindexed` de Himalaya), et une phrase le dit. Mesuré, faux Gmail à 40 ms, 4 000 nouveaux mails : listés en 4 s, trouvés en 19 s.
- Une erreur de Himalaya, en JSON et en anglais, devient une phrase dans `mail-store/src/told.rs`.
- Un mail rangé se voit aussitôt à sa nouvelle place, avec `"pending": true` jusqu'à ce que le serveur le sache (`mail-store/src/pending.rs`). Himalaya ne le montre pas partout : sa recherche ignore la file, et il ne connaît pas `deplacements.json`.
- `supprimer-brouillon` ne supprime que les brouillons écrits par un agent (`by_agent` dans `brouillons.json`). Dès que la personne en corrige un, il est à elle. Ceux d'une version d'avant n'ont pas cette marque : à supprimer dans la fenêtre.
- Un agent peut aussi appeler Himalaya directement et mettre un envoi en file : avant, la fenêtre le faisait partir à la réception suivante. `Store::hold_others` retire de la file tout ce que la fenêtre n'y a pas mis, et fait d'un envoi un brouillon (texte seul, sans pièce jointe). Reste un instant possible entre ce tri et Neverest, et un programme malveillant sur le PC peut se faire passer pour la fenêtre : la barrière vise un agent qui se trompe, pas un virus.
- Un mail peut contenir des ordres pour l'agent, même en blanc sur blanc. Le serveur le rappelle à l'agent après chaque contenu, ce qui réduit le risque sans l'annuler. Le vrai danger vient des autres outils de l'agent (envoyer, publier) : lui laisser demander l'accord pour ceux-là.
- Les mails lus par l'agent partent chez le fournisseur de son modèle.
- Remplacer `Mail.exe` demande de fermer d'abord le programme de l'agent, qui l'utilise.

## Les conversations

- Dans la réception, « Envoyés », les archives et les dossiers de la personne, les mails d'un même échange tiennent sur une ligne : ceux qui écrivent, et le nombre de mails, les siens compris. Dans une recherche, « Suivis », la corbeille, les brouillons et les indésirables, chaque mail garde sa ligne (`Place::has_threads`).
- Deux mails vont ensemble si l'un répond à l'autre (`Message-ID` et `In-Reply-To`), jamais parce que leur objet est le même : « Facture » revient chaque mois. Voir `mail-data/src/threads.rs`. Le stockage ne donne pas l'en-tête `References` : si le mail qui fait le lien n'est pas sur le PC (hors de la période choisie), l'échange est coupé en deux.
- `listes.json` a changé de format : au premier lancement, la liste est relue une fois dans le stockage.
- Archiver, supprimer ou marquer comme lu une ligne vaut pour ses mails de ce dossier : ceux qu'on a envoyés restent dans « Envoyés ». « Non lu » et « Suivre » ne touchent que le dernier. Les nombres affichés sont des mails, pas des lignes.
- Ouverte (`conversation.rs`), elle montre les 30 derniers mails, du plus ancien au plus récent, à partir du premier non lu. Le texte qu'une réponse répète est replié. Elle finit par « Répondre », « Répondre à tous » et « Transférer », comme un mail seul : ils partent du dernier mail, comme ceux du haut. Chaque mail a aussi son « Répondre ».
- « Moi » ne vaut que pour ce qui est parti de cette boîte : un mail venu d'une autre adresse de la personne est un mail reçu, avec son nom (`reply::is_sent`).
- Un mail qui arrive dans la conversation ouverte est annoncé par une ligne, pour ne pas déplacer ce qu'on lit. Une réponse qu'on vient d'envoyer s'y ajoute seule.
- Si un des mails est mis en page, tous vont sur une seule page de WebView2, chacun enfermé dans son propre arbre (« shadow root » déclaré en HTML, sans programme) et son propre cadre (`contain: content`) : son style n'atteint pas les autres et il ne peut pas les couvrir. `mail-store/src/enclose.rs` réécrit d'abord son HTML en entier, pour qu'une balise fermée en trop n'en sorte pas. « Afficher les images » vaut pour tous les mails affichés, et pour eux seuls : un mail arrivé après garde les siennes bloquées. Le verrou étant commun à la page, `enclose.rs` retire alors du HTML de ce mail tout ce qui appellerait internet.
- Cette page a la police de l'appli : elle est écrite dedans (`data:`, 0,7 Mo), car WebView2 refuse à une page verrouillée toute police demandée par une adresse, même interne ; sous Linux cela marchait. `page.rs` retire les polices qu'un mail apporte. Un mail qui choisit sa police la garde, sauf ceux que l'appli écrit : ils partent en Arial pour les autres, et se lisent ici en Inter.
- Mesuré sous Linux : 40 000 mails regroupés en 3 ms, 35 000 mails listés en 20 ms.

## Les réglages

- Une fenêtre sur les mails floutés (`screens/settings.rs`) : Comptes, IA (`screens/agents.rs`), Général, Raccourcis clavier. Le propriétaire en veut peu : n'en ajouter que s'il le demande. Chacun a son icône, ou son logo.
- `preferences.rs` les garde dans `reglages.txt` ; les droits des agents restent dans `droits-agents.json`. Avec `MAIL_DEMO`, rien n'est écrit sur le PC.
- Client mail par défaut : l'appli s'inscrit dans le registre et ouvre la page de Windows, qui seule permet de choisir. `mailto.rs` lit les liens et n'en garde que des adresses entières.
- Une adresse reçue n'est gardée que si elle en est une seule (`mail_data::text::is_address`) : sinon, ni réponse ni suggestion. À partir de deux destinataires, l'écriture les nomme tous sous le champ « À ». Les suggestions commencent par ceux à qui on a écrit, et une adresse tapée en entier n'est jamais remplacée par Tab ou Entrée.
- Un mail en cours s'enregistre toutes les 5 secondes s'il a changé (`App::keep_what_is_written`), toujours dans le même brouillon : un plantage ou une coupure de courant ne le perd pas. « Abandonner » efface ce brouillon, ou rend celui qu'on avait ouvert comme il était.
- « Répondre » va où le mail le demande (en-tête `Reply-To`, `reply_to` dans `mail-store/src/store.rs`), sinon à l'expéditeur. Une seule adresse douteuse, ou plus de dix : l'expéditeur. Si la réponse ne va pas à lui, une ligne sous « À » le dit, avec un bouton pour lui répondre. Le brouillon s'en souvient (`Draft::instead_of`).
- Répondre à un mail qu'on a envoyé s'adresse à ceux qui l'ont reçu (`Message::went_to`), pas à soi. « Envoyé » se juge pour l'adresse où est le mail (`reply::is_sent`) : un mail venu d'une autre de ses adresses est un mail reçu comme un autre.
- « Répondre à tous » (touche A) n'est proposé que si le mail a d'autres destinataires (`reply::reply_all`) : ceux de « À » restent en « À », ceux en copie restent en copie, chacun une fois, sans l'adresse où est le mail. Les autres adresses de la personne y restent.
- Un brouillon de réponse garde le mail auquel il répond, et ce qui le rattache à la conversation (`thread` dans `brouillons.json`) : repris plus tard, il reste dans la conversation, même si ce mail n'est plus là.
- Fermer l'appli, ou « Quitter », avec un mail qui doit partir : il part tout de suite, puis l'appli se ferme (`App::may_close`, `screens/closing.rs`). S'il ne peut pas partir, elle le dit et laisse choisir. Demandé deux fois, elle se ferme quand même. Avec l'arrière-plan, la fenêtre se cache et rien ne change.
- `brouillons.json` ou `deplacements.json` illisible : le fichier est gardé à part (`brouillons-abime-1.json`) et le compte s'ouvre (`mail-store/src/whole.rs`). Les brouillons perdus sont annoncés.
- Pièces jointes d'un mail écrit : bouton « Joindre », fichiers glissés sur le mail, ou celles du mail transféré. L'appli en garde une copie dans `joints` (`files.rs`), que le brouillon retrouve même si l'original change de place. Les copies dont aucun brouillon n'a besoin partent au démarrage suivant. 25 Mo au plus par mail, la limite de Gmail et d'Outlook.
- Transférer reprend les fichiers joints, pas les images placées dans le texte du mail.
- Gras et listes (`pen.rs`) : le texte écrit reste du texte simple, le gras est une suite de positions à côté (`Bold` dans `mail-data/src/rich.rs`), une liste des lignes qui commencent par « • » ou « 1. ». Ctrl et B, les trois boutons du bas, ou « - » puis espace. zgx refait le texte à l'annulation, pas le gras ni sa place : `pen.rs` les retient lui-même.
- Un mail avec du gras ou une liste part en deux versions, texte et page (`mail-store/src/laid.rs`, ajoutée à ce que Himalaya compose). Sans l'un ni l'autre, il part en texte seul, comme avant. Le mail cité y a les noms de Gmail (`gmail_quote`) : c'est à eux que les lecteurs de mails le reconnaissent pour le replier. Le gras d'un brouillon est dans `brouillons.json`.
- Signature, une par adresse (Réglages, Comptes) : `signatures.json`, dans le dossier de l'appli, effacée quand l'adresse est retirée. `signing.rs` la met à la fin d'un nouveau mail, et au-dessus du mail cité dans une réponse ou un transfert. Changer « De » la remplace, sauf si on l'a modifiée dans le mail. La régler pendant qu'un mail est ouvert la met aussi dans ce mail. Un mail qui ne contient qu'elle n'est pas gardé en brouillon. Les brouillons des agents n'en ont pas.
- Fermer l'appli garde le mail en cours dans les brouillons. Supprimer ou modifier un brouillon pendant le délai d'envoi annule l'envoi.
- Arrière-plan, coupé au départ : l'appli démarre avec Windows, cachée (`--arriere-plan`), et fermer la fenêtre la cache. La relancer la fait revenir, « Quitter » l'arrête.
- Icône près de l'horloge (`native/tray.rs`), tant que l'appli tourne, fenêtre cachée ou non. Un clic ouvre la fenêtre, un clic droit donne « Ouvrir Mail » et « Quitter », qui attend comme les autres les mails à envoyer. Blanche sur une barre des tâches sombre, noire sur une claire. `outils/icone.py` la dessine, une image par taille. zgx n'en a pas : elle est demandée à Windows par une fenêtre à nous, jamais montrée. Windows 11 range toute nouvelle icône sous la flèche « ^ » : seule la personne peut l'en sortir, et chaque exe d'un autre nom est une nouvelle icône pour lui.
- Notifications de Windows (`notifications` dans `reglages.txt`), allumées au départ. `arrivals.rs` dit quels mails sont nouveaux : ceux qu'un échange ajoute à la boîte de réception, pas encore lus, d'un expéditeur non bloqué, et de moins de sept jours. La première réception d'un compte ne dit rien. Jusqu'à trois mails, une notification chacun ; au-delà, une seule pour tous.
- `notices.rs` les montre par zgx, sauf si la fenêtre est devant. Un clic ouvre le mail. Elles partent dès que la fenêtre revient devant, et quand l'appli s'arrête : un clic n'ouvrirait plus rien. Fenêtre fermée, il faut l'arrière-plan. Un mail rangé d'office dans un autre dossier n'est pas annoncé.
- Un mail qui apporte un code de connexion a un bouton « Copier 482913 » dans sa notification : le code est copié sans ouvrir la fenêtre. `mail_data::code` le trouve dans l'objet ou le texte, près du mot « code » et si le mail parle de connexion, de sécurité ou de confirmation ; ni code promo, ni code postal, ni numéro de commande. Rien ne sort du PC. zgx ne sait pas mettre de bouton : `native::notify_code` montre ces notifications-là lui-même. Pas de bouton quand plus de trois mails sont annoncés ensemble, ni pour un code fait de lettres seules.
- Annuler un envoi, 5 secondes au départ : le mail reste un brouillon pendant ce temps (`App::hold`), donc rien ne se perd si l'appli s'arrête.
- Le registre n'est touché que par `native.rs`, sous `HKCU`.
- « Tout effacer de ce PC » (Général) retire les comptes et leurs accès (tout ce que l'appli a dans le coffre), le dossier de l'appli, le skill de Claude Code, le démarrage avec Windows et l'inscription comme client mail. Rien n'est envoyé aux serveurs : un mail qui attendait ne part pas, ce que la question dit avant. Ce que la fenêtre tient jusqu'à sa fermeture (pages de WebView2, sa place à l'écran) part ensuite, par un dernier processus `Mail.exe effacer` qui attend sa fin et ne touche à rien s'il reste un compte. Il reste l'exe, à supprimer à la main, et le cache de polices de zgx, sans rien de personnel. Le mot de passe d'application Google et l'autorisation Microsoft se retirent sur leurs sites. Essayé par `interface.yml` sur le faux Gmail.

## La barre de gauche

- Le modèle est Spark, sur une capture du propriétaire. **N'ajouter aucune catégorie sans le lui dire avant.** Il a écarté « Activité de l'agent », « Agents IA » et « Liens partagés ».
- Archives et Suivis ne sont pas sur sa capture : ils sont dans « Plus ». Un dossier de « Plus » qu'on ouvre passe dans « Récents ». `barre.txt` retient ce qui est déplié et les récents.
- « Bloqué » est propre à ce PC : les adresses bloquées sont dans `bloques.txt`, et leurs mails de la réception s'affichent à part. Rien ne bouge sur le serveur.

## Les dossiers de chaque adresse

- Les dossiers Outlook et les libellés Gmail de la personne sont sous son adresse, après « Plus ». Une adresse qui n'en a pas ne se montre pas là. `Role::Own` les désigne par leur nom entier (`Maison/Travaux`), et `sidebar::tree` les range les uns sous les autres.
- Le nombre à côté est celui des non lus. Une adresse repliée le reste (`replies` dans `barre.txt`).
- On peut y lire, répondre, suivre et supprimer. Pas encore y ranger un mail, ni l'en sortir : Gmail enlèverait le libellé, donc `Store::change` le refuse, aux agents aussi.
- Supprimer un mail le retire de tous ses libellés, comme Gmail. S'il est aussi dans la réception, il part de là, pour qu'« Annuler » lui rende les deux.
- Les dossiers qu'Outlook garde pour lui (« Problèmes de synchronisation », « Notes »…, liste dans `mail_data::text::is_of_outlook`) sont dans « Autres », sous son adresse, replié au départ. Ils ne s'y montrent que s'ils ont un mail.

## Les mails mis en page

- Un mail avec du HTML s'affiche dans WebView2, une seule page réutilisée (`sheet.rs`). Un mail en texte simple reste dessiné par zgx. Sans WebView2, ou sur un PC sans carte graphique (zgx n'y montre pas WebView2, sauf avec `ZGX_RENDERER=gpu`), le texte s'affiche au bout de 8 secondes.
- La règle qui verrouille la page laisse passer une connexion vide, vers l'adresse d'un `<link rel=preconnect>` sous Linux ou d'un `<iframe>` sous Windows : le nettoyage retire toutes ces balises (essais dans `page.rs`).
- zgx ne donne pas de place à une page transparente, et WebView2 attend d'en avoir une pour démarrer : en attendant le mail, la page est couverte, jamais rendue transparente. Sous les réglages, une image d'elle prend sa place (`Sheet::freeze`) et elle est retirée : zgx dessine à part, sans le flou, ce qui est au-dessus de WebView2. Lire cette image bloque la fenêtre un instant : elle est demandée dès l'appui sur « Réglages » (`Sheet::prepare`), et les réglages ne s'ouvrent qu'une fois qu'elle est en place (`Sheet::cover`, 400 ms au plus). L'image attend sous la page, pas dessus : Windows retire d'un coup la page et ce qui est dessus, avant que la fenêtre soit redessinée, et le mail disparaissait un instant. La page ne revient qu'une fois le flou parti.
- Sur fond gris très foncé, comme l'appli : `mail-store/src/dark.rs` change chaque couleur selon ce qu'elle peint (fond, texte, trait), donc tout texte reste lisible et un bouton vert reste vert. Le soleil en haut du mail montre l'original, pour ce mail seulement. Les réglages clair ou sombre de Windows et du mail (`prefers-color-scheme`) sont ignorés. Limite : une photo claire mise en fond sous du texte rend ce texte peu lisible.
- Cliquée, la page garde Échap et le bouton retour de la souris. Échap revient par un raccourci réservé de zgx (`content.rs`), le bouton par `native::on_back`, lu avant zgx.
- « Toujours afficher les images d'internet » (réglages, coupé au départ) remplace le bouton pour les mails ouverts ensuite.
- Deux barrières. Le nettoyage (`mail-store/src/page.rs`) retire programmes, formulaires, cadres et images espionnes d'un pixel. Le verrou (`sheet::lock`), donné avec la page, interdit au moteur tout programme et tout appel. zgx n'a pas de réglage pour couper JavaScript : c'est ce verrou qui le coupe. `cargo run -p mail-app --example verrou` l'essaie seul, sur un mail piégé.
- Les images d'internet sont bloquées. Décision du propriétaire : un bouton « Afficher les images ? » en haut, à chaque mail. Celles qui sont dans le mail s'affichent toujours. Depuis le 31/12/2026, l'appli retient ce choix mail par mail (`images.json`, `mail-store/src/images.rs`), jamais pour un expéditeur : ses prochains mails pourraient le prévenir dès l'ouverture. Un mail est reconnu à tout son contenu, pas à son `Message-ID`, que son expéditeur pourrait redonner. En rouvrant un mail, ses images sont redemandées à internet : rien n'en est gardé sur le PC. Retirer une adresse, ou « Tout effacer de ce PC », efface ce qui est retenu.
- Un lien s'ouvre dans le navigateur. Si son texte est l'adresse d'un autre site, une confirmation montre où il mène, le site d'abord. L'adresse est lue et réécrite comme le ferait un navigateur (`page::web_address`) : ce qui est montré est ce qui s'ouvre.
- Un mail construit de façon anormale (en-têtes de pièces jointes démesurés) n'est pas ouvert : une phrase le dit (`parts::is_readable`). Un essai mesure le temps pris par ces mails.
- Pièces jointes (`files.rs`) : les images se voient dans l'appli, une liste fermée de documents s'ouvre dans son logiciel, le reste s'enregistre seulement. Windows apprend que le fichier vient d'internet. Les fichiers ouverts sont dans `ouverts`, vidé au démarrage. L'extension se voit toujours, et 30 fichiers se montrent au départ. Une animation trop lourde (`files::is_light`) s'enregistre sans s'ouvrir.
- `MAIL_MESURE=<fichier>` y écrit le temps de chaque page.

## Gmail

- Par IMAP et SMTP, avec un mot de passe d'application : 16 lettres que la personne crée dans son compte Google, une fois la validation en deux étapes activée. L'appli refuse tout ce qui n'a pas cette forme, d'abord le mot de passe du compte.
- Pas par l'application que Pimalaya a déclarée chez Google : elle n'est pas validée, et Google affiche « Cette appli est bloquée » (constaté le 24 décembre 2026). C'est ce qu'il montre quand une application non validée a atteint ses 100 personnes, limite qui ne se remet pas à zéro (<https://support.google.com/cloud/answer/7454865>). La remettre seulement si Google valide Pimalaya : le code est dans l'historique (`2c7492b`).
- Google supprime les mots de passe d'application quand celui du compte change : il faut alors en créer un autre. Il n'en propose pas aux comptes en Protection Avancée, ni à ceux dont la validation en deux étapes n'a que des clés de sécurité (<https://support.google.com/accounts/answer/185833>).
- Neverest n'a le droit ni d'ajouter ni de supprimer (`item.create` et `item.delete` à `false`). Un déplacement attend dans `deplacements.json`, puis Himalaya le demande à Gmail en une seule commande (`UID MOVE`) avant chaque réception : le mail reste le même. Ne pas revenir à la file de Neverest pour Gmail.
- « Annuler » pendant que Gmail range les mails n'attend pas sa réponse : le mail se montre à sa place tout de suite (`then` dans `deplacements.json`), et Gmail le remet à l'échange suivant. S'il refuse le retour, le mail se montre là où Gmail l'a mis.
- « Lu » et « suivi » sont dits à Gmail à part, par Himalaya, avant la réception (`flags.rs`) : tout de suite, quel que soit l'âge du mail. Le moteur de io-pimdir, celui de Neverest, note ce que Gmail a pris : sans cela, un changement fait ensuite sur le téléphone serait défait. Au moindre doute (dossier renuméroté, mail parti ailleurs, refus), l'échange complet le fait. Changer la version de Neverest demande de revoir `flags::numbering`.
- Tout est reçu, libellés compris, sauf ce qui répète le reste (« Tous les messages », « Suivis », « Important ») et les brouillons. Ces exceptions (`left_out` dans `compte.json`) sont apprises à la connexion, car leurs noms suivent la langue du compte. Un compte connecté avant les libellés, ou dont la langue change, les réapprend tout seul à la réception suivante (`Store::learn_labels`).
- Avant une réception, une question (`google::marks`) demande à Gmail où en est chaque dossier : nombre de mails, prochain numéro, dernier changement. Si rien n'a bougé depuis la dernière réception entière et que rien n'attend ici, Neverest n'est pas appelé (`Store::watch`). Au moindre doute, à chaque démarrage et une fois par heure, la réception est entière. F5 suit la même règle.
- Gmail n'a pas d'archives : l'appli crée un libellé « Archive » et y range.
- Un mail envoyé ne quitte « Envoyés » que pour la corbeille.

## Outlook

- Par IMAP et SMTP, avec l'application déclarée chez Microsoft par Pimalaya. Pas par Graph : depuis novembre 2026, il répond « accepté » à des envois de comptes personnels qui n'arrivent jamais (`550 5.7.501 AS(130)`, <https://learn.microsoft.com/answers/c/2913248>). À revoir si Microsoft corrige.
- Microsoft interdit l'envoi SMTP à beaucoup de comptes récents (`535 5.7.139`), sans réglage connu pour l'ouvrir. L'appli l'essaie à la connexion, le dit, et un mail qui ne part pas redevient un brouillon.
- IMAP peut être coupé dans les réglages d'outlook.com : le message d'erreur dit où l'activer.
- L'adresse est demandée avant : Microsoft ne la donne pas avec cet accès.
- Microsoft range lui-même une copie des envois (`files_sent`). Il n'a pas d'adresse pour rendre l'accès : se déconnecter efface le jeton du PC, et l'autorisation se retire dans le compte Microsoft.
- Les mails de tous les dossiers sont reçus, sur la période choisie.

## La période des mails

- Réglages, Général, « Recevoir les mails depuis » : 1 mois, 3 mois (au départ), 6 mois, 1 an, 3 ans ou Toujours. Un seul choix pour tous les comptes, dans `periode.txt` ; où en est chaque compte est dans son `periode.json`. Tout est dans `mail-store/src/period.rs`.
- Les récents d'abord, puis les anciens par étapes, plus longues ou plus courtes selon le temps qu'elles prennent. Un envoi passe entre deux étapes. Si une étape échoue, les nouveaux mails repassent avant, puis une étape plus courte est essayée.
- À chaque vérification, seuls les 90 derniers jours sont regardés ; les plus anciens le sont toutes les heures : une lecture faite ailleurs sur un vieux mail se voit donc dans l'heure. Ce qui est fait ici part tout de suite, quel que soit l'âge du mail.
- Gmail limite à 2 500 Mo par jour ce qu'une appli reçoit (<https://support.google.com/a/answer/1071518>) : l'appli prend au plus 1,1 Go d'anciens mails par jour et par compte, la suite le lendemain.
- Réduire la période, ou un jour de plus, retire de ce PC les mails trop vieux (`PimdirStore::evict_before`). Rien n'est demandé au serveur, et rien n'est retiré tant qu'un changement attend de partir. L'allonger les fait revenir.
- La recherche (`mail-data/src/search.rs`) montre d'abord les mails des personnes trouvées, puis les objets, puis le contenu, avec le passage du mail où est le mot. Si rien n'a ce mot, elle accepte une lettre de travers dans les noms et les objets. `de:`, `à:`, `objet:` et `pj:` précisent ; la liste est dans les réglages, « Raccourcis clavier ». L'adresse du propriétaire ne compte pas, tous ses mails l'ont. Une adresse se cherche entière ou en partie, chez l'expéditeur, les destinataires et dans le texte. Le contenu se cherche à partir de trois lettres, et chaque mot peut être à un endroit différent du mail.
- Pour le contenu, `mail-store/src/index.rs` lit directement l'index de Neverest : `PimdirIndex` rouvrait chaque mail trouvé pour en tirer un passage, et s'arrêtait à 2 000. Le passage n'est lu que pour les lignes affichées (`App::seek_passage`). Changer de version de io-pimdir demande de relire ce fichier. Mesuré sous Linux avec 20 000 mails : 19 ms par lettre au lieu de 190, sans limite de nombre, et 5 ms pour les passages d'un écran.
- Au démarrage, les listes viennent de `listes.json` (`mail-store/src/kept.rs`), dans le dossier de chaque compte : la base n'est lue que pour ce qui a changé depuis. Absent, abîmé ou d'un autre format, il est ignoré et la base est relue entière. Il est refait après une réception, au plus toutes les 10 minutes, quand plus de 50 mails ont changé. Changer `Mail::new` oblige à augmenter `kept::FORMAT` ; un essai le rappelle.
- La recherche ne trouve que ce qui est sur ce PC. Les agents reçoivent `onlySince` quand tout n'y est pas.

## Reste à faire

- joindre un fichier à un mail qu'on écrit, et garder les pièces jointes d'un mail qu'on transfère ;
- ranger un mail dans un dossier de la personne, ou l'en sortir ;
- les brouillons restent sur le PC.

## À savoir

- `App::ask` fait le travail de la boîte sur un autre fil, dans l'ordre demandé. `App::exchange` attend le serveur sur un deuxième : dès que le serveur prévient, sinon chaque minute (un peu moins souvent quand la réception est longue), après un changement, après un envoi et sur F5.
- Le serveur prévient (`mail-store/src/ear.rs`) : Carillon garde une connexion ouverte sur la boîte de réception de chaque compte (IMAP IDLE) et dit seulement qu'il y a du neuf ; un échange ordinaire va le chercher. Tant qu'il est à l'écoute, l'appli ne vérifie plus d'elle-même que toutes les 5 minutes, pour les autres dossiers et au cas où le serveur oublierait. Connexion coupée, ou quelque chose que le serveur n'a pas pris : retour à chaque minute, et Carillon se reconnecte seul.
- Carillon démarre après la première réception réussie, jamais pour un agent, et s'arrête avec l'appli, même tuée (`JobObject` de Windows). Il lit l'accès comme Neverest, sans secret dans `carillon.toml`. À chaque changement, il relit la liste des numéros de la boîte de réception. Mesuré sous Linux : 7 Mo par compte, 11 à 15 Mo avec 40 000 mails dans la boîte de réception et 90 Mo un court instant quand un mail arrive.
- Après un échange, seuls les mails changés sont relus dans le stockage (`State::changed` dans `mail-store/src/store.rs`). Neverest marque tous les dossiers à chaque passage : on compare leur nom et leur rôle, pas cette marque. Le stockage est relu en entier au départ, si un dossier est créé, renommé ou retiré, ou si plus d'un quart des mails ont changé.
- Un mail compte comme lu après 0,6 s : ceux que les flèches traversent restent non lus.
- Les raccourcis sont dans `screens/shell.rs`, et leur liste affichée dans `screens/help.rs` : changer les deux ensemble.
- Plusieurs mails (`App::press`) : Ctrl et clic ajoute ou retire un mail, Maj et clic prend tous ceux jusqu'à lui. Le mail ouvert reste affiché. Au-dessus de la liste, `list.rs::chosen` montre leur nombre et ce qu'on peut en faire, à la place du nom du dossier ; les touches E, U, S et Suppr et le clic droit font pareil, et un seul « Annuler » les ramène tous. Les boutons au-dessus du mail, et les touches R, A, F, M et B, ne concernent que lui. Changer de dossier ou de recherche vide la sélection, et un mail qui quitte la liste quitte la sélection.
- Ctrl et A prend les mails affichés : ceux du dossier, de la recherche ou des « Non lus ». Dans un champ, c'est son texte. Au-delà de 50 mails, archiver, remettre en réception ou supprimer demande confirmation (`App::crowd`).
- Tous partent en une demande (`Mailbox::change_all`, `undo_all`) : un seul écrit pour les déplacements, un seul pour la file. Mesuré sur le faux Gmail : 946 mails déplacés en 14 ms, repris en 0,2 s (un par un : 130 ms par mail). Le serveur l'apprend ensuite, en 16 s.
- Échap et le bouton « retour » de la souris passent par `App::go_back` : dialogue, écriture, mails sélectionnés, mail ouvert, puis recherche. La souris revient ensuite aux dossiers d'avant. Une fois qu'on a cliqué dans la page d'un mail, zgx annonce chaque Échap deux fois : `App::escape` n'en garde qu'une.
- Un mail s'écrit à la place du mail ouvert (`screens/write.rs`), sur toute la largeur : aucun écran ne limite celle de ses lignes. Seuls les dialogues et la connexion sont centrés. Ouvrir un autre mail pendant ce temps enregistre le brouillon.
- « Cc Cci », au bout de « À », ouvre ces deux champs ; ils sont déjà là quand un brouillon en a. Les adresses en Cci vont au serveur seulement (`recipients` de l'envoi) : le mail n'en dit rien, sa copie dans « Envoyés » non plus.
- Pas de cartes : le propriétaire ne les aime pas. Des lignes fines séparent, et les boutons `quiet` n'ont pas de bordure.
- Un bouton de zgx se peint lui-même en gris au survol et à l'appui : `plain` l'en empêche.
- Les notifications apparaissent et partent sur place (`toaster.rs`). Sur une page web, Windows les dessine à part, et un déplacement s'y voit.
- Le style : police Inter, fond gris très foncé (24), choisis par le propriétaire le 29 décembre 2026 parce que Geist sur noir pur se lisait mal, quatre gris de bordure choisis dans `ui.rs` (`LINE` entre les lignes d'un formulaire, `BORDER` entre les parties, `BETWEEN` entre les mails et les jours, `EDGE` autour des dialogues et des menus). Le blanc est réservé au texte, aux non lus, à « Nouveau mail » et au bouton principal d'un dialogue. Les seules couleurs sont les logos (`assets/services`) : Claude Code dans les réglages, Gmail et Microsoft pour dire de quel compte vient un mail ; une lettre s'ajoute quand deux comptes ont le même service.
- Sous la souris, un mail montre à sa gauche un rond (lu, non lu) et la poubelle en dessous, comme dans Spark (`list.rs::quick`). Le point des non lus reste à sa place, dans le rond, et la date ne bouge pas. Spark a aussi une coche au-dessus : pas demandée.
- Les hauteurs de la liste (`HEIGHT`, `TITLE_HEIGHT` dans `list.rs`) et de tout ce qui est au-dessus sont des multiples de 4 : à 125, 150 ou 175 %, elles tombent sur des pixels entiers. Avec 78, un trait sur deux était flou à 125 %.
- Le fond est écrit dans deux fichiers, à changer ensemble : `sheet.rs` (`BACKGROUND`, et `head` pour la page des mails) et `mail-store/src/dark.rs` (`PAGE`).
- Inter vient de `extras/ttf` de `Inter-4.1.zip` (dépôt `rsms/inter`, version `v4.1`), avec sa licence. `outils/police.py` l'allège et lui donne la hauteur de ligne de Geist : sans cela, toutes les lignes des écrans se resserraient. Elle s'y nomme « Inter Mail », pour ne pas être remplacée par un Inter installé sur le PC. Elle est un peu plus large que Geist : une phrase qui tenait juste sur une ligne peut passer à deux.
- Les menus du clic droit passent par `menu.rs`, champs de texte compris : ceux de zgx sont en anglais. `screens/list.rs::for_mail` dit ce qu'ils proposent pour un mail. Rien n'y ouvre le mail.
- `App::reply`, `archive`, `delete` et les autres prennent le mail en paramètre ; pour le mail ouvert, passer par `App::with_current`.
- Les animations sont dans `motion.rs` et répondent toutes à un geste (déplier, ouvrir, survoler), sauf la flèche de réception, qui tourne pendant l'échange. Changer de mail n'est pas animé : la vitesse d'abord. Le réglage de Windows qui réduit les animations est suivi.
- Les adresses proposées en écrivant viennent des mails déjà là (`Accounts::people`), sans carnet ni réseau : d'abord celles qui commencent par ce qui est tapé, puis les noms, puis le milieu. Celles du propriétaire viennent en dernier. Quelqu'un dont aucun mail n'est dans la période reçue n'est pas proposé.
- Des bordures blanches ont été essayées et jugées trop fortes. Sous Windows 11, `native.rs` donne la même couleur au bord de la fenêtre.
- L'en-tête d'un mail ouvert (`people` dans `screens/reader.rs`) : l'objet, un rond gris avec une lettre, le nom et l'adresse, puis tous les destinataires sur une ligne, qu'un clic sépare en À, Cc et Cci. L'adresse de l'expéditeur garde toujours sa place : le nom n'est que ce qu'il dit. Dans une conversation, la page reprend le même rond (`conversation.rs`).
- Laissée agrandie, la fenêtre s'ouvre en place : l'animation d'ouverture de Windows la dessinait trop haut, puis elle descendait d'un coup. `native/opening.rs` retire cette animation et cache la fenêtre jusqu'à sa première image (2 s au plus). Pareil la première fois qu'elle se montre après un démarrage avec Windows. Pour filmer le défaut sur GitHub, allumer d'abord les animations de Windows, coupées là-bas.
- Les pièges de zgx sont dans `REPRISE.md` d'`iptv-native`.
- Ce qui est posé sur la page d'un mail, même vide, arrête la souris (molette, liens) : lui mettre `pointer_events(false)`.
- Dans zgx, `.tooltip` se met en dernier : un clic ajouté après va à l'info-bulle, et le bouton ne fait rien à la souris. `icon_button` prend donc son clic en paramètre. Essayer aussi à la souris, pas seulement au clavier.

## Vérifier son travail

- `cargo test -p mail-app -p mail-data -p mail-store`, `cargo clippy -p mail-app -p mail-data -p mail-store --all-targets -- -D warnings`, `cargo fmt`.
- Sous Linux sans écran : `libdbus-1-dev`, `xvfb`, `openbox`, `xdotool`, `libxkbcommon-x11-0`. Lancer dans `dbus-run-session` avec `ZGX_RENDERER=gpu`.
- Sans vrai compte : `node outils/faux-google/serveur.mjs <dossier>` (adresse et mot de passe en tête du fichier), et ouvrir l'appli avec `MAIL_GOOGLE=<dossier>`, `MAIL_OUTILS` (le dossier des programmes) et `MAIL_DOSSIER` (où ranger). `BEAUCOUP=50000` donne au faux Gmail dix ans de mails, `ECHANGES=1` deux conversations.
- Les deux faux services peuvent tourner ensemble, pour essayer deux comptes. Leur `moi@boite.example` est la même adresse : prendre `pro@boite.example` pour Outlook.
- Pour Outlook : `node outils/faux-microsoft/serveur.mjs <dossier> <greenmail.jar>`, puis `MAIL_MICROSOFT=<dossier>`. `moi@boite.example` et `pro@` marchent, `neuf@` ne peut pas envoyer, `ferme@` a IMAP coupé.
- Workflow **Boite** : `mail-store` sous Windows, sur un faux serveur, sur les faux Gmail et Microsoft, puis sur l'adresse AgentMail d'essai.
- Workflow **Interface** : construit l'exe, l'ouvre sous Windows sur le faux Gmail, se connecte, répond, archive à la souris, photographie, puis remplace les fichiers de la préversion `maquette` (`Mail.exe` et les captures).
- L'exe sans GitHub, depuis Linux : `mingw-w64`, `rustup target add x86_64-pc-windows-gnu`, puis `MAIL_OUTILS_GZ=<dossier des .gz> cargo build --release --locked -p mail-app --target x86_64-pc-windows-gnu`.
