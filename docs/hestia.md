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
- Un navigateur de ces dernières années (WebGPU ou WebGL2).

## Installer

1. Sur GitHub, dans **Actions › Build for HestiaCP**, ouvrez la dernière construction et
   téléchargez `mailcraft-hestia-x86_64` (ou `aarch64` pour un serveur ARM).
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

| Dans le navigateur | |
|---|---|
| Lire, marquer, classer, déplacer, supprimer | oui |
| Écrire, répondre, transférer, pièces jointes (25 Mo) | oui, copie dans « Envoyés » |
| Les dossiers existants, avec leurs sous-dossiers | oui, les 500 messages les plus récents de chacun |
| Chercher | par expéditeur, objet et début du texte, dans ces messages-là |
| Créer, renommer ou supprimer un dossier du serveur | pas encore |
| Brouillons partagés avec les autres appareils | pas encore : un brouillon reste dans ce navigateur |
| Nouveaux mails signalés à l'instant | pas encore : Envoyer/Recevoir, à la main ou à intervalle régulier |
| Agenda, contacts, tâches | dans ce navigateur seulement, pas sur le serveur |
| Filtres, réponse d'absence, changement de mot de passe | restent dans HestiaCP |
| L'assistant (commandes par écrit ou à la voix) | dans le programme de bureau, pas encore dans le navigateur |

Roundcube a des choses que MailCraft n'a pas encore (la création de dossiers, le carnet d'adresses
sur le serveur). Gardez-le installé, et passez vos domaines un par un.

C'est une première version. Elle est testée avec de vrais Dovecot et Exim réglés comme ceux de
HestiaCP et dans Chrome, mais aucun audit de sécurité extérieur n'a été fait. Commencez par un domaine
à vous.

## Sur un téléphone, Android ou iPhone

Ouvrez la même adresse, `https://webmail.votredomaine`, sur le téléphone : des pages faites pour lui
s'affichent, de quelques kilo-octets chacune, sans rien à télécharger d'avance.

- **Android** (Chrome) : menu ⋮ › *Ajouter à l'écran d'accueil*.
- **iPhone** (Safari) : *Partager* › *Sur l'écran d'accueil*.

MailCraft s'ouvre alors comme une application, avec son icône. On y lit, cherche, répond, transfère,
joint des photos et des fichiers, classe, archive et supprime. Pour écrire à la voix, touchez le micro
du clavier. Les images qui viendraient d'ailleurs ne sont jamais chargées.

Ce n'est pas une application des magasins : pas de notification à l'arrivée d'un mail, et il faut une
connexion pour lire. L'heure affichée est celle du serveur. La version ordinateur reste accessible dans
☰ *Dossiers*.

## Comment ça marche

```text
navigateur ──HTTPS──> nginx ──socket privé──> mailcraft-webmail ──127.0.0.1──> Dovecot (143), Exim (587)
```

Un navigateur ne peut pas parler IMAP. L'application web parle JMAP, et `mailcraft-webmail`, un petit
programme sur le serveur, traduit. Il ne garde rien sur le disque.

- **Mot de passe.** Il est vérifié par Dovecot, gardé en mémoire le temps de la session, puis
  effacé : à la déconnexion, après 8 heures sans activité, au bout de 7 jours, ou à l'arrêt du service.
  Changer le mot de passe dans HestiaCP met fin aux sessions ouvertes à leur prochaine reconnexion à
  Dovecot. Il n'est jamais donné à la page, ni écrit dans un journal.
- **Essais.** Après 10 mauvais mots de passe sur une adresse, ou 20 depuis un même endroit, il faut
  attendre 15 minutes.
- **Envoi.** On n'envoie que depuis l'adresse avec laquelle on est connecté.
- **Sur le serveur.** Le service tourne sous son propre utilisateur, sans aucun droit, et ne peut
  joindre que la machine elle-même. Seul nginx accède à son socket.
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
| Les anciens écrans restent après une mise à jour | rechargez la page |
