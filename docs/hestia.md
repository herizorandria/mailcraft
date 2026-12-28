# MailCraft comme webmail sur HestiaCP

MailCraft s'ajoute aux webmails de HestiaCP, à côté de Roundcube et de SnappyMail. Vous choisissez,
domaine par domaine, lequel répond sur `webmail.votredomaine`. Roundcube reste installé : on y
revient avec une commande.

Vos utilisateurs se connectent avec l'adresse et le mot de passe qu'ils ont déjà. Aucun message
n'est déplacé ni copié ailleurs : MailCraft lit et écrit dans la même boîte Dovecot que Roundcube,
Outlook ou un téléphone.

## Ce qu'il faut

- HestiaCP avec nginx (seul, ou devant Apache : le choix par défaut), Dovecot et Exim.
- Un certificat SSL sur le webmail du domaine (Mail › le domaine › SSL, Let's Encrypt). Sans HTTPS,
  la connexion est refusée : le mot de passe ne doit pas voyager en clair.
- Un navigateur de ces dernières années (avec WebGPU ou WebGL2 pour la version complète).

## Légère ou complète

| | Légère (conseillée) | Complète |
|---|---|---|
| Archive | `mailcraft-hestia-light-…` | `mailcraft-hestia-…` |
| Sur ordinateur | les pages du téléphone, avec les dossiers à gauche | l'application complète, comme le programme de bureau |
| Première ouverture | quelques dizaines de Ko | plusieurs Mo sur ordinateur, quelques dizaines de Ko sur téléphone |
| Navigateur | tous les récents, sans WebGPU ni WebGL | WebGPU ou WebGL2 |
| Mail dans le navigateur | rien n'y est gardé | gardé jusqu'à la déconnexion |
| Brouillons sur le serveur | partout | sur téléphone |
| Assistant IA | partout | partout (sur ordinateur, dans un panneau à droite) |
| Agenda, contacts, tâches, règles | non | dans le navigateur seulement |

Pour passer de l'une à l'autre, lancez `./install.sh` de l'autre archive : les mails, les signatures, la clé de
l'assistant et le choix de chaque domaine restent.

## Installer

1. Sur GitHub, dans **Actions › Build for HestiaCP**, ouvrez la dernière construction et
   téléchargez `mailcraft-hestia-light-x86_64`, ou `mailcraft-hestia-x86_64` pour la version complète
   (`aarch64` pour un serveur ARM).
2. Envoyez l'archive sur le serveur, puis, en root :

   ```sh
   tar -xzf mailcraft-hestia-*.tar.gz
   cd mailcraft-hestia-*/
   ./install.sh
   ```

   Le script ne change aucun domaine. (GitHub donne un `.zip` qui contient l'archive : faites
   d'abord `unzip`.)
3. Essayez sur **un** domaine :

   ```sh
   v-add-mail-domain-webmail UTILISATEUR DOMAINE mailcraft
   ```

   ou dans HestiaCP : *Mail › le domaine › Modifier › Client webmail › mailcraft*. Ouvrez ensuite
   `https://webmail.DOMAINE`.

Revenir à Roundcube : la même commande avec `roundcube` à la place de `mailcraft`.
Mettre à jour : relancez `./install.sh` de la nouvelle archive (les personnes connectées devront se
reconnecter). Retirer : `/opt/mailcraft-webmail/uninstall.sh` ; les domaines qui utilisaient
MailCraft repassent à Roundcube.

## Ce qui marche, ce qui manque

Ce tableau est celui de la version complète sur ordinateur ; les pages légères sont décrites plus bas.

| Dans le navigateur | |
|---|---|
| Lire, marquer, classer, déplacer, supprimer | oui |
| Écrire, répondre, transférer, pièces jointes (25 Mo) | oui, copie dans « Envoyés » |
| Les dossiers existants, avec leurs sous-dossiers | oui, les 500 messages les plus récents de chacun |
| Chercher | par expéditeur, objet et début du texte, dans ces messages-là |
| Créer, renommer ou supprimer un dossier du serveur | pas encore |
| Brouillons partagés avec les autres appareils | sur téléphone, oui ; dans la version ordinateur, pas encore : un brouillon reste dans ce navigateur |
| Nouveaux mails signalés à l'instant | pas encore : Envoyer/Recevoir, à la main ou à intervalle régulier |
| Agenda, contacts, tâches | dans ce navigateur seulement, pas sur le serveur |
| Filtres, réponse d'absence, changement de mot de passe | restent dans HestiaCP |
| Signature, la vôtre ou celle de l'entreprise | oui, voir plus bas |
| L'assistant (commandes par écrit ou à la voix) | oui, dans un onglet à part |

Roundcube a des choses que MailCraft n'a pas encore (la création de dossiers, le carnet d'adresses
sur le serveur). Gardez-le installé, et passez vos domaines un par un.

C'est une première version. Elle est testée avec de vrais Dovecot et Exim réglés comme ceux de
HestiaCP et dans Chrome, mais aucun audit de sécurité extérieur n'a été fait. Commencez par un domaine
à vous.

## Les pages légères : sur un téléphone, et partout avec la version légère

Avec la version complète, un ordinateur ouvre toujours l'application : `/m/` y ramène aussi. Sur un téléphone,
« Interface complète » est retenu dans le navigateur, et `/?light` revient aux pages légères.

Ouvrez la même adresse, `https://webmail.votredomaine`, sur le téléphone : des pages faites pour lui
s'affichent, de quelques kilo-octets chacune, sans rien à télécharger d'avance.

- **Android** (Chrome) : menu ⋮ › *Ajouter à l'écran d'accueil*.
- **iPhone** (Safari) : *Partager* › *Sur l'écran d'accueil*.

MailCraft s'ouvre alors comme une application, avec son icône. On y lit, cherche, répond, transfère,
joint des photos et des fichiers, classe, archive et supprime. Les images qui viendraient d'ailleurs ne sont jamais chargées.

- **Non lus** ne montre que les messages à lire.
- **Sélectionner** coche plusieurs messages (ou **Tout cocher**, pour la page), à archiver, supprimer,
  marquer ou déplacer d'un coup. Dans la corbeille, une question s'affiche avant de supprimer définitivement.
- **Garder en brouillon** enregistre le message dans le dossier Brouillons du serveur : on le reprend avec
  **Continuer**, ici, dans Roundcube ou dans Outlook. D'un brouillon mis en forme ailleurs, seul le texte
  est repris, et la page le dit.
- **Cci** : les autres destinataires ne voient pas ces adresses ; la copie dans « Envoyés » les garde.

Ce n'est pas une application des magasins : pas de notification à l'arrivée d'un mail, et il faut une
connexion pour lire. L'heure affichée est celle du serveur. La version ordinateur reste accessible dans
*Dossiers*.

## L'assistant IA

Facultatif, et arrêté tant que vous ne l'allumez pas. En root, sur le serveur :

```sh
/opt/mailcraft-webmail/assistant.sh
```

Le script demande le fournisseur (Groq, Google Gemini, OpenAI, ou **Autre** : l'URL et le modèle de tout
serveur compatible OpenAI) et votre clé, qui ne s'affiche pas.
Il faut systemd 247 ou plus récent (Debian 11, Ubuntu 22.04). `assistant.sh off` l'arrête et efface la clé.

**Tout régler dans MailCraft.** Pour ne rien écrire sur le serveur, dites seulement qui a le droit :

```sh
/opt/mailcraft-webmail/assistant.sh page vous@votredomaine
```

Cette personne touche **Assistant** (ou *Dossiers › Réglages de l'assistant*), tape l'adresse, la clé et le modèle,
puis **Tester** et **Enregistrer**. Rien n'est rempli d'avance ; **Voir les modèles** montre ceux du serveur.
Le changement vaut tout de suite, pour toutes les boîtes. La clé ne s'affiche plus jamais, et une autre adresse
de serveur demande la sienne.

Le bouton **Assistant** apparaît alors sur chaque liste et sur chaque message, et, dans la version complète,
en haut à droite de la fenêtre : il ouvre l'assistant dans un panneau à droite, à propos du message choisi. On écrit sa demande, ou on touche **Parler** : « résume mes mails non lus »,
« archive les newsletters », « réponds à Vola que c'est d'accord ». **Écouter** lit la réponse.

- Chaque mail cité a son lien et sa fiche, avec **Répondre** (l'assistant prépare le texte), **Archiver**, **Lu** et
  **Suivre**. Sous la réponse, il propose ce que vous pourriez demander ensuite.
- Un rendez-vous ou une échéance lus dans un mail s'ajoutent à l'agenda : **Ajouter à mon agenda** donne un fichier
  `.ics`, que le téléphone, Outlook ou MailCraft ouvrent ; **Google Agenda** ouvre la page déjà remplie. L'assistant ne
  lit pas votre agenda : ce serveur n'en a pas.
- Il lit et il propose. Classer, archiver ou mettre à la corbeille se fait quand on touche
  **Appliquer** ; un mail part quand on l'a relu et qu'on touche **Envoyer**.
- Chacun accepte d'abord, sur son téléphone, que ses demandes et les mails nécessaires aillent chez le
  fournisseur.
- 150 demandes par jour et par adresse au plus. C'est votre clé, donc votre facture : fixez aussi une
  limite chez le fournisseur.
- Allumé, le service peut joindre internet, ce qui lui est interdit autrement.

## MCP

**Des outils pour l'assistant.** Dans *Réglages de l'assistant › Outils MCP*, l'administrateur donne un nom, l'adresse d'un
serveur MCP (transport HTTP) et, s'il en faut une, sa clé. **Essayer et ajouter** ne garde que ce qui répond. L'assistant de
toutes les boîtes s'en sert alors, avec cette clé. Un outil que son serveur déclare en lecture seule (`readOnlyHint`) est
utilisé directement ; tout autre s'affiche avec ce qui serait envoyé, et attend **Accepter**. Chacun accepte de nouveau
l'assistant quand un service s'ajoute. Huit serveurs au plus ; ceux qui demandent une connexion OAuth ne sont pas pris en charge.

**Une boîte pour un autre programme.** Sur `https://webmail.votredomaine/m/mcp` (ou en bas de l'assistant), chacun crée une
clé pour Claude Code, n8n… : adresse `https://webmail.votredomaine/mcp`, en-tête `Authorization: Bearer` suivi de la clé. Elle
s'affiche une fois. Elle permet de chercher et de lire, et, si on coche la case, de ranger et d'écrire des brouillons ; jamais
d'envoyer ni de supprimer définitivement. **Retirer** la coupe aussitôt, et changer le mot de passe de la boîte aussi. Le
serveur garde l'empreinte de la clé, et le mot de passe de la boîte chiffré avec elle.

## Les signatures

Une signature s'ajoute aux nouveaux messages et aux réponses, au-dessus du texte cité. La case
**Avec ma signature** la retire d'un message.

**La sienne.** Sur `https://webmail.votredomaine/m/signature` (sur téléphone : *Dossiers › Signature*) :
tapez quelques lignes, collez un code HTML, ou choisissez un fichier `.html`. Elle sert sur le téléphone
et, au prochain chargement de la page, dans la version ordinateur, sous le nom « Webmail ».

**Celle de l'entreprise.** Déposez sur le serveur, dans `/etc/mailcraft-webmail/signatures/` :

- `votredomaine.html` : pour toutes les adresses du domaine ;
- `prenom@votredomaine.html` : pour une seule adresse, avant celle du domaine ;
- `people.csv` : les informations de chacun, enregistrées depuis Excel en CSV.

```html
<p><b>{{name}}</b><br>{{title}}<br>Tél. {{phone}}<br>
<img src="https://www.votredomaine/logo.png" alt="Votre société" width="120"></p>
```

```text
email;name;title;phone
rado@votredomaine;Rado Andria;Gérant;034 00 000 00
```

Le fichier est relu à chaque message : rien à redémarrer. Une personne ne peut pas la remplacer sur sa
page, mais peut l'enlever d'un message. Limite : 64 Ko par signature ; mettez le logo en ligne, en `https`.

### Avec Letsignit

Letsignit installe ses signatures tout seul dans Microsoft 365 et Google Workspace. Nous n'avons pas
trouvé de connexion prévue pour un serveur comme HestiaCP ; demandez-leur si cela a changé. Avec
MailCraft :

- **Webmail et téléphone** : copiez le code HTML de la signature faite dans Letsignit, et déposez-le
  comme ci-dessus, pour une personne ou pour le domaine. Si elle change dans Letsignit, il faut la
  déposer de nouveau.
- **Programme de bureau, sous Windows** : si l'application Letsignit met la signature dans Outlook
  sur cet ordinateur, ouvrez *Fichier › Signatures*, choisissez **Fichier**, puis le `.htm` qui est dans
  `%APPDATA%\Microsoft\Signatures`. MailCraft le relit à chaque nouveau message, donc une mise à jour
  de ce fichier suit toute seule. Les images de ce fichier doivent avoir une adresse web : celles du
  dossier à côté ne sont pas reprises.

Nous n'avons pas de compte Letsignit : ces deux façons sont testées avec des signatures HTML et des
fichiers au format d'Outlook, pas avec Letsignit lui-même.

## Comment ça marche

```text
navigateur ──HTTPS──> nginx ──socket privé──> mailcraft-webmail ──127.0.0.1──> Dovecot (143), Exim (587)
```

Un navigateur ne peut pas parler IMAP. L'application web parle JMAP, et `mailcraft-webmail`, un petit
programme sur le serveur, traduit. Il ne garde sur le disque que les signatures.

- **Mot de passe.** Il est vérifié par Dovecot, gardé en mémoire le temps de la session, puis
  effacé : à la déconnexion, après 8 heures sans activité, au bout de 7 jours, ou à l'arrêt du service.
  Changer le mot de passe dans HestiaCP met fin aux sessions ouvertes à leur prochaine reconnexion à
  Dovecot. Il n'est jamais donné à la page, ni écrit dans un journal.
- **Essais.** Après 10 mauvais mots de passe sur une adresse, ou 20 depuis un même endroit, il faut
  attendre 15 minutes.
- **Envoi.** On n'envoie que depuis l'adresse avec laquelle on est connecté.
- **Sur le serveur.** Le service tourne sous son propre utilisateur, sans aucun droit, et ne peut
  joindre que la machine elle-même (et internet, si vous allumez l'assistant). Seul nginx accède à son socket.
- **Dans le journal du service.** Chaque connexion réussie : l'adresse mail, l'adresse IP et l'heure, pour
  repérer un mot de passe volé (`journalctl -u mailcraft-webmail | grep "signed in"`). Jamais de mot de
  passe ni de contenu de message. Ce sont des données personnelles : la durée de conservation est celle du
  journal de votre serveur.
- **Dans le navigateur.** Un message n'est téléchargé que quand on l'ouvre. Le navigateur garde
  l'expéditeur, l'objet et le début de chacun, pour rouvrir vite. **Se déconnecter** les
  efface, avec les brouillons non envoyés : à faire sur un ordinateur partagé.

## En cas de problème

| | |
|---|---|
| L'état du service | `systemctl status mailcraft-webmail` |
| Ce qu'il dit | `journalctl -u mailcraft-webmail` |
| Page « 502 Bad Gateway » | le service est arrêté : `systemctl restart mailcraft-webmail` |
| « Le serveur de mail ne répond pas » | `systemctl status dovecot exim4` |
| Une page blanche ou un message sur WebGL | ajoutez `?webgl` à l'adresse, ou essayez un navigateur récent |
| Changer la langue | tout est en français ; pour suivre le navigateur : `systemctl edit mailcraft-webmail`, puis `[Service]` et `Environment=MAILCRAFT_LANGUAGE=` sur deux lignes, et redémarrez le service |
| Les anciens écrans restent après une mise à jour | rechargez la page |
