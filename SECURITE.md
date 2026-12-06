# Sécurité : comptes et accès réseau

## 1. Comptes de l'application (toujours actifs)

* Au premier lancement, l'application demande de **créer le compte administrateur** (identifiant + mot de passe
  d'au moins 8 caractères avec lettres et chiffres). Ensuite, **rien n'est visible sans connexion**.
* Menu **Comptes utilisateurs** (administrateurs) : créer des comptes, choisir leur rôle, les désactiver,
  donner un nouveau mot de passe provisoire, voir les dernières connexions.

| Rôle | Peut faire |
|---|---|
| Administrateur | tout, y compris tarifs, paramètres, import, sauvegarde et comptes |
| Gestion | clients, devis, factures, contrats, création en lot, charges |
| Consultation | voir seulement, aucune modification |

* Les droits sont vérifiés par la base de données elle-même à chaque écriture, pas seulement en cachant des boutons.
* Mots de passe **chiffrés** (Argon2id, sel propre à chaque compte) : personne, même avec le fichier de base, ne
  peut les relire.
* **5 essais manqués** en 15 minutes ⇒ compte bloqué 15 minutes. Le message ne dit pas si c'est l'identifiant ou
  le mot de passe qui est faux.
* **Verrouillage automatique** après 30 minutes sans activité (réglable dans Comptes utilisateurs).
* « Mon compte » (votre nom, en bas du menu) : chacun change son mot de passe (l'ancien est demandé).

## 2. Accès depuis un navigateur

L'application est un serveur web (port 9080, voir [DOCKER.md](DOCKER.md)). La session est gardée dans un cookie
`HttpOnly` / `SameSite=Strict` ; elle se ferme avec « Se déconnecter », après la période d'inactivité, ou dès qu'un
administrateur désactive le compte.

* **HTTP non chiffré** : le trafic peut être lu sur le réseau. Utilisez l'application sur le réseau local ou à
  travers un VPN (WireGuard, OpenVPN…). Pour un accès direct par internet, placez un reverse proxy HTTPS devant
  (Caddy, Nginx Proxy Manager…) et n'ouvrez pas le port 9080 lui-même.
* Plusieurs personnes peuvent travailler en même temps, chacune avec son compte et ses droits.
* Sauvegardez régulièrement le dossier `donnees/` (la base) et `documents/`.
* **Mails** : si un serveur d'envoi (SMTP) est réglé, son mot de passe est enregistré dans la base (jamais réaffiché).
  Utilisez de préférence un mot de passe d'application dédié, révocable, et protégez les sauvegardes de la base.
